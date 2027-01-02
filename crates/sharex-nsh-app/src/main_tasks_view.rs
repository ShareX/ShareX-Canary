//! Main window task area: TaskBar (search, filter chips, view toggle, Clear), HotkeyPanel (empty state),
//! TaskListView (7 columns + preview pane), ThumbnailView (responsive cards + combine drag/drop),
//! window drop overlay, and delete confirmations.

use nsh_base::{button, input, switch};
use nsh_core::{
    color::hsla,
    desktop::WindowKind,
    element::{
        DragValue, Position, desktop::popup_menu_at, desktop::window as app_window,
        image as nsh_image,
    },
    geometry::{Points, px, size},
    prelude::*,
};
use sharex_core::{
    ImagePreviewLocation, ImagePreviewVisibility, TaskStatus, TaskViewMode, ThumbnailTitleLocation,
    ThumbnailViewClickAction,
    files::{is_image_file, is_text_file, is_video_file},
    locale::decimal,
    settings::ImageCombinerOrientation,
};
use sharex_icons::app as i;
use sharex_l10n::{history as h, main as m, tr};
use sharex_nsh_history::{
    dialogs::{self, HistoryModal, PromptAction},
    thumbs::Thumb,
};
use sharex_nsh_ui::{ActionVariant, Rgba8Ext, ShareXTheme, action_button, card};
use sharex_theme::Rgba8;
use sharex_uploaders::DataKind;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::{
    main_task_menu::{
        self, OpenItem, build_nodes_for_store, execute_delete_files, is_working_status,
        nodes_to_menu_items,
    },
    store::{AppStore, CaptureEntry, DropKind},
};

const MIN_COLUMN_WIDTH: f32 = 24.0;
const STATUS_ICON_WIDTH: f32 = 24.0;
const DEFAULT_WIDTHS: [f32; 6] = [150.0, 65.0, 125.0, 80.0, 55.0, 70.0];
const COLUMN_COUNT: usize = DEFAULT_WIDTHS.len();

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TaskFilter {
    #[default]
    All,
    Images,
    Videos,
}

impl TaskFilter {
    pub fn shows(self, entry: &CaptureEntry) -> bool {
        let path = entry
            .path
            .as_deref()
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(&entry.label));
        let gif = path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("gif"));
        match self {
            TaskFilter::All => true,
            TaskFilter::Images => {
                (is_image_file(&path) && !gif)
                    || (entry.path.is_none() && entry.image_preview.is_some())
            }
            TaskFilter::Videos => is_video_file(&path) || gif,
        }
    }
}

#[cfg(test)]
fn normalize_query(text: &str) -> String {
    text.trim().to_lowercase()
}

pub fn entry_result_url(entry: &CaptureEntry) -> Option<&str> {
    [&entry.shortened_url, &entry.url]
        .into_iter()
        .flatten()
        .map(String::as_str)
        .find(|u| !u.is_empty())
}

pub fn entry_title(entry: &CaptureEntry) -> String {
    if !entry.label.is_empty() {
        return entry.label.clone();
    }
    match &entry.path {
        Some(path) => sharex_core::files::file_name(path),
        None => tr(m::ThumbnailItemViewModel_UntitledTask).to_owned(),
    }
}

#[cfg(test)]
fn matches_task(entry: &CaptureEntry, query: &str, filter: TaskFilter) -> bool {
    filter.shows(entry)
        && (query.is_empty()
            || entry_title(entry).to_lowercase().contains(query)
            || entry_result_url(entry).is_some_and(|u| u.to_lowercase().contains(query)))
}

#[derive(Clone, Debug, PartialEq)]
pub struct ColumnLayout {
    pub widths: [f32; COLUMN_COUNT],
}

impl Default for ColumnLayout {
    fn default() -> Self {
        Self {
            widths: DEFAULT_WIDTHS,
        }
    }
}

impl ColumnLayout {
    pub fn load(widths: &[i32]) -> Self {
        let mut layout = Self::default();
        for (idx, w) in layout.widths.iter_mut().enumerate() {
            if let Some(&stored) = widths.get(idx).filter(|&&v| v > 0) {
                *w = (stored as f32).max(MIN_COLUMN_WIDTH);
            }
        }
        layout
    }

    pub fn width(&self, column: usize) -> f32 {
        self.widths.get(column).copied().unwrap_or(65.0)
    }
}

pub fn size_string(bytes: u64, binary: bool) -> String {
    const DECIMAL: [&str; 7] = ["B", "KB", "MB", "GB", "TB", "PB", "EB"];
    const BINARY: [&str; 7] = ["B", "KiB", "MiB", "GiB", "TiB", "PiB", "EiB"];
    let step: u64 = if binary { 1024 } else { 1000 };
    if bytes < step {
        return format!("{bytes} B");
    }
    let place = ((bytes as f64).ln() / (step as f64).ln())
        .floor()
        .clamp(1.0, 6.0) as i32;
    let number = bytes as f64 / (step as f64).powi(place);
    let suffix = if binary {
        BINARY[place as usize]
    } else {
        DECIMAL[place as usize]
    };
    format!("{} {suffix}", decimal(number, 2))
}

pub fn proper_time_span(span: Duration) -> String {
    let seconds = span.as_secs();
    let time = format!("{:02}:{:02}", seconds / 60 % 60, seconds % 60);
    match seconds / 3600 {
        0 => time,
        hours => format!("{hours}:{time}"),
    }
}

pub fn status_text(entry: &CaptureEntry) -> String {
    let key = match entry.task_status {
        TaskStatus::InQueue => m::TaskListView_InQueue,
        TaskStatus::Preparing if entry.downloading && entry.path.is_some() => {
            m::UploadTask_DownloadAndUpload_Downloading
        }
        TaskStatus::Working if entry.upload_cancel.is_some() => m::UploadTask_DoUploadJob_Uploading,
        TaskStatus::Preparing | TaskStatus::Working
            if entry.data_kind == DataKind::Text
                || (entry.image_preview.is_some() && entry.path.is_none()) =>
        {
            m::UploadTask_Prepare_Preparing
        }
        TaskStatus::Preparing | TaskStatus::Working => m::UploadTask_Prepare_Starting,
        TaskStatus::Stopping => m::UploadTask_Stop_Stopping,
        TaskStatus::Stopped => m::UploadTask_OnUploadCompleted_Stopped,
        TaskStatus::Failed => m::TaskManager_task_UploadCompleted_Error,
        TaskStatus::Completed => m::UploadTask_OnUploadCompleted_Done,
        TaskStatus::History => m::TaskListView_History,
    };
    tr(key).to_owned()
}

#[derive(Clone, PartialEq)]
pub struct RowCells {
    pub status_icon: &'static str,
    pub status: String,
    pub progress: String,
    pub speed: String,
    pub elapsed: String,
    pub remaining: String,
    pub url: String,
}

pub fn row_cells(entry: &CaptureEntry, binary_units: bool) -> RowCells {
    let status_icon = match entry.task_status {
        TaskStatus::InQueue => i::CLOCK,
        TaskStatus::Preparing | TaskStatus::Working | TaskStatus::Stopping => i::UPLOAD,
        TaskStatus::Stopped => i::CIRCLE_STOP,
        TaskStatus::Failed => i::CIRCLE_X,
        TaskStatus::History => i::HISTORY,
        TaskStatus::Completed => i::CIRCLE_CHECK,
    };
    if entry.task_status == TaskStatus::History {
        return RowCells {
            status_icon,
            status: tr(m::TaskListView_History).to_owned(),
            progress: entry.started.format("%-m/%-d/%Y %-I:%M:%S %p").to_string(),
            speed: String::new(),
            elapsed: String::new(),
            remaining: String::new(),
            url: entry_result_url(entry)
                .map(str::to_owned)
                .or_else(|| entry.path.clone())
                .unwrap_or_default(),
        };
    }
    if entry.task_status == TaskStatus::InQueue {
        return RowCells {
            status_icon,
            status: tr(m::TaskListView_InQueue).to_owned(),
            progress: String::new(),
            speed: String::new(),
            elapsed: String::new(),
            remaining: String::new(),
            url: String::new(),
        };
    }

    let mut progress_col = String::new();
    let mut speed_col = String::new();
    let mut elapsed_col = String::new();
    let mut remaining_col = String::new();
    let progress = entry.progress.as_ref().filter(|p| p.length > 0);
    if let Some(p) = progress {
        progress_col = format!(
            "{} / {}",
            size_string(p.position, binary_units),
            size_string(p.length, binary_units)
        );
        if p.speed > 0.0 {
            speed_col = format!("{}/s", size_string(p.speed as u64, binary_units));
        }
        elapsed_col = proper_time_span(p.elapsed);
        remaining_col = proper_time_span(p.remaining().unwrap_or_default());
    }
    let status = match progress.filter(|_| entry.task_status == TaskStatus::Working) {
        Some(p) => format!("{}%", decimal(p.percentage(), 1)),
        None => status_text(entry),
    };
    let url = match entry.task_status {
        TaskStatus::Failed => String::new(),
        _ => entry_result_url(entry)
            .map(str::to_owned)
            .or_else(|| entry.path.clone())
            .unwrap_or_default(),
    };
    RowCells {
        status_icon,
        status,
        progress: progress_col,
        speed: speed_col,
        elapsed: elapsed_col,
        remaining: remaining_col,
        url,
    }
}

pub fn placeholder_icon(entry: &CaptureEntry) -> &'static str {
    let name = entry
        .path
        .as_deref()
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(&entry.label));
    if name.as_os_str().is_empty() {
        i::FILE
    } else if is_video_file(&name) {
        i::FILE_VIDEO
    } else if is_text_file(&name) {
        i::FILE_TEXT
    } else if is_image_file(&name) {
        i::FILE_IMAGE
    } else {
        i::FILE
    }
}

pub fn overlay_text(kind: DropKind) -> (&'static str, &'static str) {
    match kind {
        DropKind::Files => (
            tr(m::MainWindow_ReleaseToUploadFiles),
            tr(m::MainWindow_FilesDroppedUploadDescription),
        ),
        DropKind::Text => (
            tr(m::MainWindow_ReleaseToUploadText),
            tr(m::MainWindow_TextDroppedUploadDescription),
        ),
    }
}

/// Top task bar (Search, All/Images/Videos filters, Thumbnail/List view toggles, Clear).
pub fn task_bar(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    when(
        move || store.show_task_bar.get(),
        move || {
            let search_box = view()
                .w(px(240.0))
                .h(px(28.0))
                .flex_row()
                .items_center()
                .gap_2()
                .px_2()
                .rounded(px(4.0))
                .bg(move || t.bg_panel())
                .border_1()
                .border_color(move || t.control_border())
                .child(
                    view()
                        .text_color(move || t.text_secondary())
                        .child(sharex_nsh_ui::icon(i::SEARCH, 14.0)),
                )
                .child(
                    input()
                        .flex_1()
                        .placeholder(tr(m::MainWindow_SearchTasks))
                        .value(move || store.task_search_query.get())
                        .on_change(move |v: &str| store.search_history(v.to_owned()))
                        .text_color(move || t.text()),
                )
                .child(when(
                    move || !store.task_search_query.get().is_empty(),
                    move || {
                        button()
                            .accessibility_label(tr(m::MainWindow_ClearSearch))
                            .tooltip(sharex_nsh_ui::styled_tooltip(
                                t,
                                tr(m::MainWindow_ClearSearch),
                            ))
                            .on_press(move || store.search_history(String::new()))
                            .w(px(20.0))
                            .h(px(20.0))
                            .items_center()
                            .justify_center()
                            .rounded(px(3.0))
                            .child(
                                view()
                                    .text_color(move || t.text_secondary())
                                    .child(sharex_nsh_ui::icon(i::CAPTION_CLOSE, 12.0)),
                            )
                    },
                ));

            let filter_chip = move |filter: TaskFilter, label: &'static str| {
                let on = move || store.task_filter.get() == filter;
                button()
                    .accessibility_label(label)
                    .on_press(move || {
                        store.task_filter.set(filter);
                        if filter == TaskFilter::All {
                            store.uploaded_only.set(false);
                            store.favorites_only.set(false);
                        }
                        store.refresh_history();
                    })
                    .h(px(28.0))
                    .px_3()
                    .rounded(px(4.0))
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .border_1()
                    .bg(move || {
                        if on() {
                            t.accent()
                        } else {
                            t.control_bg()
                        }
                    })
                    .border_color(move || {
                        if on() {
                            t.accent_border()
                        } else {
                            t.control_border()
                        }
                    })
                    .child(text(label).text_size(px(12.0)).text_color(move || {
                        if on() {
                            t.accent_fg()
                        } else {
                            t.text_secondary()
                        }
                    }))
            };

            let view_btn = move |mode: TaskViewMode,
                                 preview: bool,
                                 label: &'static str,
                                 icon_key: &'static str| {
                let active = move || {
                    store.view_mode.get() == mode
                        && (mode == TaskViewMode::ListView
                            || store.grid_preview_open.get() == preview)
                };
                button()
                    .accessibility_label(label)
                    .tooltip(sharex_nsh_ui::styled_tooltip(t, label))
                    .on_press(move || {
                        store.grid_preview_open.set(preview);
                        store.set_view_mode(mode);
                    })
                    .w(px(28.0))
                    .h(px(28.0))
                    .rounded(px(4.0))
                    .items_center()
                    .justify_center()
                    .bg(move || {
                        if active() {
                            t.control_bg_hover()
                        } else {
                            Hsla::transparent_black()
                        }
                    })
                    .child(
                        view()
                            .text_color(move || {
                                if active() {
                                    t.accent()
                                } else {
                                    t.text_secondary()
                                }
                            })
                            .child(sharex_nsh_ui::icon(icon_key, 15.0)),
                    )
            };

            let clear_label = move || {
                if store.view_mode.get() == TaskViewMode::ListView {
                    tr(m::MainWindow_ClearTaskList)
                } else {
                    tr(m::MainWindow_ClearThumbnailView)
                }
            };

            view()
                .h(px(40.0))
                .px_2()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_2()
                .bg(move || t.control_bg())
                .border_b_1()
                .border_color(move || t.separator())
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(search_box)
                        .child(filter_chip(TaskFilter::All, tr(m::MainWindow_FilterAll)))
                        .child(filter_chip(TaskFilter::Images, tr(m::MainWindow_FilterImages)))
                        .child(filter_chip(TaskFilter::Videos, tr(m::MainWindow_FilterVideos))),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_1()
                        .child(view_btn(
                            TaskViewMode::ThumbnailView,
                            false,
                            tr(m::ApplicationSettingsWindow_ThumbnailView),
                            i::GRID,
                        ))
                        .child(view_btn(
                            TaskViewMode::ThumbnailView,
                            true,
                            tr(m::MainWindow_GridWithPreview),
                            i::IMAGE_HISTORY,
                        ))
                        .child(view_btn(
                            TaskViewMode::ListView,
                            true,
                            tr(m::ApplicationSettingsWindow_ListView),
                            i::LIST_VIEW,
                        ))
                        .child(
                            view()
                                .w(px(1.0))
                                .h(px(18.0))
                                .mx_1()
                                .bg(move || t.separator()),
                        )
                        .child(
                            button()
                                .accessibility_label(move || Some(SharedString::from(clear_label())))
                                .tooltip(sharex_nsh_ui::styled_tooltip(t, clear_label))
                                .disabled(move || store.entry_count() == 0)
                                .on_press(move || store.request_clear_view())
                                .w(px(28.0))
                                .h(px(28.0))
                                .rounded(px(4.0))
                                .items_center()
                                .justify_center()
                                .disabled_style(|s| s.opacity(0.4))
                                .child(
                                    view()
                                        .text_color(move || t.text_secondary())
                                        .child(sharex_nsh_ui::icon(i::CLEAR_LIST, 15.0)),
                                ),
                        ),
                )
        },
    )
}

pub(crate) fn visible_entries(store: AppStore) -> Vec<CaptureEntry> {
        let query = store.task_search_query.get();
        let filter = store.task_filter.get();
        let uploaded = store.uploaded_only.get();
        let favorites = store.favorites_only.get();
        let advanced = store.advanced_filters.get();
        let history = store.history_items.get();
        let by_id: std::collections::HashMap<_, _> =
            history.iter().map(|item| (item.id, item)).collect();
        let wildcard = sharex_history::Wildcard::new(query.trim());
        let most_recent_first = store.show_most_recent_task_first.get();
        let mut visible = store.entries.with(|list| {
            list.iter()
                .filter(|entry| {
                    let history_id = store.history_row_id(entry.id);
                    let item = history_id.and_then(|id| by_id.get(&id).copied());
                    if store.history_db_enabled() {
                        if entry.id >= crate::store::HISTORY_ID_BIT {
                            return store.history_results_current();
                        }
                        if history_id.is_some()
                            && store.history_query_is_active()
                            && !super::main_task_menu::is_working_status(entry.task_status)
                        {
                            return store.history_results_current() && item.is_some();
                        }
                    }
                    let matches = query.trim().is_empty()
                        || [
                            entry_title(entry),
                            entry.path.clone().unwrap_or_default(),
                            entry_result_url(entry).unwrap_or_default().to_owned(),
                            entry.host.clone(),
                        ]
                        .iter()
                        .any(|field| wildcard.is_match(field));
                    filter.shows(entry)
                        && matches
                        && (!uploaded || entry_result_url(entry).is_some())
                        && (!favorites || item.is_some_and(|item| item.favorite()))
                        && (advanced.kind.is_empty()
                            || format!("{:?}", entry.data_kind)
                                .eq_ignore_ascii_case(&advanced.kind))
                        && (advanced.host.is_empty()
                            || entry
                                .host
                                .to_lowercase()
                                .contains(&advanced.host.to_lowercase()))
                        && (advanced.url.is_empty()
                            || entry_result_url(entry).is_some_and(|url| {
                                url.to_lowercase().contains(&advanced.url.to_lowercase())
                            }))
                        && advanced
                            .from_date
                            .is_none_or(|date| entry.started.date_naive() >= date)
                        && advanced
                            .to_date
                            .is_none_or(|date| entry.started.date_naive() <= date)
                        && (!advanced.hide_missing_files || !entry_file_missing(store, entry))
                })
                .cloned()
                .collect::<Vec<_>>()
        });
        // Entries are kept newest first, this session's before history. With the setting off the list reads oldest
        // first: history pages from the database already come in that order, and the session's tasks go last.
        if !most_recent_first {
            visible.reverse();
            if store.history_db_enabled() {
                let (mut ordered, session): (Vec<_>, Vec<_>) =
                    visible.into_iter().partition(|entry| entry.id >= crate::store::HISTORY_ID_BIT);
                ordered.reverse();
                ordered.extend(session);
                visible = ordered;
            }
        }
        visible
}

/// Full Tasks workspace: TaskBar + HotkeyPanel (when empty) or List/Thumbnail view + Context menu + Drop overlay.
pub fn tasks_workspace(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let modal = signal(None);
    let filtered = computed(move || visible_entries(store));

    view()
        .relative()
        .flex_1()
        .flex_col()
        .on_context_menu(move |e: &ContextMenuEvent| {
            let nodes = main_task_menu::area_menu(
                store.view_mode.get_untracked() == TaskViewMode::ListView,
                store.entry_count(),
            );
            let items = nodes_to_menu_items(store, nodes, Vec::new());
            let _ = popup_menu_at(items, e.page_position);
        })
        .on_press(move |_: &PressEvent| {
            store.clear_task_selection();
        })
        .child(task_bar(store))
        .child(history_controls(store, modal, filtered))
        .child(when(
            move || store.history_load_error.with(Option::is_some),
            move || {
                text(move || {
                    store
                        .history_load_error
                        .get()
                        .map(|(title, message)| format!("{title}: {message}"))
                        .unwrap_or_default()
                })
                .text_color(move || t.text_secondary())
            },
        ))
        .child(
            view()
                .flex_1()
                .p_3()
                .gap_3()
                .child(when(
                    move || {
                        store.entry_count() == 0
                            && !store.history_loading.get()
                            && !store.history_query_is_active()
                    },
                    move || empty_hotkey_panel(store),
                ))
                .child(when(
                    move || {
                        !store.history_loading.get()
                            && (store.entry_count() > 0 || store.history_query_is_active())
                            && filtered.with(Vec::is_empty)
                    },
                    move || {
                        view()
                            .flex_1()
                            .items_center()
                            .justify_center()
                            .gap_2()
                            .child(
                                view()
                                    .text_color(move || t.text_secondary())
                                    .child(sharex_nsh_ui::icon(i::SEARCH, 36.0)),
                            )
                            .child(
                                text(tr(m::MainWindow_NoMatchingTasks))
                                    .text_size(px(14.0))
                                    .text_color(move || t.text_secondary()),
                            )
                    },
                ))
                .child(when(
                    move || {
                        store.entry_count() > 0
                            && !filtered.with(Vec::is_empty)
                            && store.view_mode.get() == TaskViewMode::ListView
                    },
                    move || list_with_preview(store, filtered, modal),
                ))
                .child(when(
                    move || {
                        store.entry_count() > 0
                            && !filtered.with(Vec::is_empty)
                            && store.view_mode.get() == TaskViewMode::ThumbnailView
                    },
                    move || {
                        view()
                            .flex_1()
                            .flex_row()
                            .min_w_0()
                            .gap_3()
                            .child(dynamic(move || {
                                let _ = store.thumbnail_size.get();
                                thumbnail_grid(store, filtered, modal)
                            }))
                            .child(when(
                                move || store.grid_preview_open.get(),
                                move || preview_panel(store, modal, true),
                            ))
                    },
                )),
        )
        .child(history_modals(store, modal))
}

fn history_image(store: AppStore, entry: &CaptureEntry, size: Option<(u32, u32)>) -> Thumb {
    let _ = store.thumb_rev.get();
    if let Some(path) = entry.path.as_deref().map(Path::new) {
        return store.thumbs.with(|thumbs| {
            if !is_image_file(path) {
                return thumbs.probe(path);
            }
            if let Some((width, height)) = size {
                thumbs.thumbnail(path, width, height)
            } else {
                thumbs.preview(path)
            }
        });
    }
    store.thumbs.with(|thumbs| {
        if thumbs.session_image(entry.id).is_some() {
            thumbs.get_session_thumb(entry.id, size.is_none())
        } else if let Some((src, width, height)) = entry.image_preview.clone() {
            Thumb::Ready { src, width, height }
        } else {
            Thumb::Unavailable
        }
    })
}

fn entry_file_missing(store: AppStore, entry: &CaptureEntry) -> bool {
    let _ = store.thumb_rev.get();
    entry.path.as_deref().is_some_and(|path| {
        store
            .thumbs
            .with(|thumbs| matches!(thumbs.probe(Path::new(path)), Thumb::Missing))
    })
}

fn selected_entry(store: AppStore) -> Option<CaptureEntry> {
    let ids = store.selected_task_ids.get();
    visible_entries(store).into_iter().find(|entry| ids.contains(&entry.id))
}

fn run_preview_action(store: AppStore, command: main_task_menu::Command, entry: CaptureEntry) {
    let mut parser = sharex_core::name_parser::NameParser::new(
        sharex_core::name_parser::NameParserType::Default,
    );
    main_task_menu::run_command(store, command, &[entry], &mut parser);
}

fn preview_fit_size(img_w: u32, img_h: u32, max_w: f32, max_h: f32) -> (f32, f32) {
    let scale = (max_w / img_w.max(1) as f32)
        .min(max_h / img_h.max(1) as f32)
        .min(1.0);
    (
        (img_w as f32 * scale).max(1.0),
        (img_h as f32 * scale).max(1.0),
    )
}

fn preview_panel(
    store: AppStore,
    modal: Signal<Option<HistoryModal>>,
    side: bool,
) -> impl IntoElement {
    use main_task_menu::{Command, CopyItem};
    let t = store.theme;
    let content = card(t)
        .min_w_0()
        .overflow_hidden()
        .p_3()
        .gap_2()
        .child(dynamic(move || {
        let Some(entry) = selected_entry(store) else {
            return view()
                .flex_1()
                .w_full()
                .items_center()
                .justify_center()
                .child(
                    text(tr(h::HistoryWindows_Select_an_item_to_preview))
                        .text_color(move || t.text_secondary()),
                )
                .into_element();
        };
        let image = history_image(store, &entry, None);
        let missing = matches!(image, Thumb::Missing);
        let body = match image {
            Thumb::Ready { src, width, height } => {
                let max_w = if side {
                    (store.image_preview_width.get().clamp(180, 600) as f32 - 26.0).max(120.0)
                } else {
                    480.0
                };
                let max_h = if side {
                    320.0
                } else {
                    (store.image_preview_height.get().clamp(120, 460) as f32 - 80.0).max(80.0)
                };
                let (fit_w, fit_h) = preview_fit_size(width, height, max_w, max_h);
                nsh_image(src).w(px(fit_w)).h(px(fit_h)).into_element()
            }
            Thumb::Loading => text(tr(h::HistoryWindows_Loading)).into_element(),
            Thumb::Missing => text(tr(m::MainWindow_MissingFile)).into_element(),
            Thumb::Unavailable => text(tr(h::HistoryWindows_No_image_preview)).into_element(),
        };
        let actions = view().flex_row().flex_wrap().gap_1();
        let mut panel = view()
            .w_full()
            .min_w_0()
            .gap_2()
            .child(text(entry_title(&entry)).truncate())
            .child(
                view()
                    .w_full()
                    .min_w_0()
                    .overflow_hidden()
                    .items_center()
                    .justify_center()
                    .child(body),
            );
        if let Some(url) = entry_result_url(&entry) {
            panel = panel.child(text(url.to_owned()).truncate().text_size(px(11.0)));
        }
        if store.history_row_id(entry.id).is_none() {
            panel = panel.child(text(tr(m::MainWindow_SessionOnly)).text_size(px(11.0)));
        }
        let mut buttons = actions;
        if entry.path.is_some() && !missing {
            for (label, command) in [
                (tr(h::HistoryWindows_Open), Command::Open(OpenItem::File)),
                (
                    tr(h::HistoryWindows_Folder),
                    Command::Open(OpenItem::Folder),
                ),
                (tr(h::HistoryWindows_Upload_file), Command::Upload),
                (tr(h::HistoryWindow_Delete), Command::DeleteFile),
            ] {
                let entry = entry.clone();
                buttons = buttons.child(action_button(
                    t,
                    label,
                    ActionVariant::Secondary,
                    move || {
                        run_preview_action(store, command, entry.clone());
                    },
                ));
            }
            if entry
                .path
                .as_deref()
                .is_some_and(|path| is_image_file(Path::new(path)))
            {
                for (label, command) in [
                    (tr(h::HistoryWindows_Image), Command::Copy(CopyItem::Image)),
                    (tr(h::HistoryWindows_Edit_image), Command::EditImage),
                ] {
                    let entry = entry.clone();
                    buttons = buttons.child(action_button(
                        t,
                        label,
                        ActionVariant::Secondary,
                        move || {
                            run_preview_action(store, command, entry.clone());
                        },
                    ));
                }
            }
        }
        if entry.path.is_some() || entry_result_url(&entry).is_some() {
            let copy = entry.clone();
            buttons = buttons.child(action_button(
                t,
                tr(h::HistoryWindows_Copy),
                ActionVariant::Secondary,
                move || {
                    run_preview_action(store, Command::TryCopy, copy.clone());
                },
            ));
        }
        if let Some(id) = store.history_row_id(entry.id) {
            let favorite = store.history_items.with(|items| {
                items
                    .iter()
                    .find(|item| item.id == id)
                    .is_some_and(|item| item.favorite())
            });
            let favorite_label = if favorite {
                tr(h::HistoryWindow_Unfavorite)
            } else {
                tr(h::HistoryWindows_Favorite)
            };
            buttons = buttons
                .child(action_button(
                    t,
                    favorite_label,
                    ActionVariant::Secondary,
                    move || store.toggle_history_favorite(id),
                ))
                .child(action_button(
                    t,
                    tr(h::HistoryWindows_Edit_item),
                    ActionVariant::Secondary,
                    move || open_history_edit(store, id, modal),
                ));
        }
        let id = entry.id;
        buttons = buttons.child(action_button(
            t,
            tr(h::HistoryWindows_Delete_from_history),
            ActionVariant::Secondary,
            move || store.remove_tasks(&[id]),
        ));
        panel.child(buttons).into_element()
    }));
    if side {
        content
            .w(move || px(store.image_preview_width.get().clamp(180, 600) as f32))
            .flex_none()
    } else {
        content.min_h(move || px(store.image_preview_height.get().clamp(120, 460) as f32))
    }
}

fn history_controls(
    store: AppStore,
    modal: Signal<Option<HistoryModal>>,
    filtered: Memo<Vec<CaptureEntry>>,
) -> impl IntoElement {
    let t = store.theme;
    let advanced = signal(false);
    let chip = move |label, active: Signal<bool>| {
        sharex_nsh_ui::choice_chip(
            t,
            label,
            move || active.get(),
            move || {
                active.update(|value| *value = !*value);
                store.refresh_history();
            },
        )
    };
    let controls = view()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap_1()
        .px_2()
        .child(chip(tr(m::MainWindow_FilterUploaded), store.uploaded_only))
        .child(chip(tr(h::HistoryWindows_Favorites), store.favorites_only))
        .child(sharex_nsh_ui::choice_chip(
            t,
            tr(h::HistoryWindows_Advanced),
            move || advanced.get(),
            move || advanced.update(|value| *value = !*value),
        ))
        .child(action_button(
            t,
            tr(h::HistoryWindows_Import),
            ActionVariant::Secondary,
            move || {
                modal.set(Some(HistoryModal::Import {
                    folder: String::new(),
                    images_only: false,
                    skip_duplicates: true,
                    status: String::new(),
                    importing: false,
                }));
            },
        ))
        .child(action_button(
            t,
            tr(h::HistoryWindows_Settings),
            ActionVariant::Secondary,
            move || {
                let settings = if store.view_mode.get_untracked() == TaskViewMode::ListView {
                    dialogs::settings_from_history(&store.history_settings.get_untracked())
                } else {
                    dialogs::settings_from_image_history(
                        &store.image_history_settings.get_untracked(),
                    )
                };
                modal.set(Some(settings));
            },
        ))
        .child(action_button(
            t,
            tr(h::StatsWindow_Refresh),
            ActionVariant::Secondary,
            move || store.restore_history_view(),
        ))
        .child(
            text(move || {
                if store.history_loading.get() {
                    tr(h::HistoryWindows_Loading).to_owned()
                } else {
                    let shown = filtered.with(Vec::len);
                    let loaded = store.history_items.with(Vec::len);
                    format!(
                        "{shown} / {}",
                        shown.max(loaded) + store.history_total.get().saturating_sub(loaded)
                    )
                }
            })
            .text_size(px(12.0))
            .text_color(move || t.text_secondary()),
        );
    view()
        .gap_1()
        .child(controls)
        .child(when(
            move || advanced.get(),
            move || advanced_history_controls(store),
        ))
        .child(when(
            move || store.pending_undo.with(Option::is_some),
            move || {
                view()
                    .test_id("history-undo-banner")
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .p_2()
                    .bg(move || t.bg_panel())
                    .child(text(move || {
                        let count = store
                            .pending_undo
                            .with(|undo| undo.as_ref().map_or(0, |undo| undo.items.len()));
                        sharex_nsh_history::format_count(
                            tr(m::MainWindow_RemovedFromHistoryFormat),
                            count,
                        )
                    }))
                    .child(action_button(
                        t,
                        tr(m::MainWindow_Undo),
                        ActionVariant::Secondary,
                        move || store.undo_history_delete(),
                    ))
            },
        ))
}

fn advanced_history_controls(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let chrome = move |width| {
        input().w(px(width)).h(px(28.0)).px_2().rounded(px(4.0))
            .bg(move || t.bg_panel()).border_1().border_color(move || t.control_border())
            .text_color(move || t.text())
    };
    let field = move |label,
                      get: fn(&sharex_history::AdvancedHistoryQuery) -> &String,
                      set: fn(&mut sharex_history::AdvancedHistoryQuery, String)| {
        chrome(110.0)
            .placeholder(label)
            .value(move || store.advanced_filters.with(|query| get(query).clone()))
            .on_change(move |value: &str| {
                store.set_history_advanced(|query| set(query, value.to_owned()))
            })
    };
    let date = move |upper: bool| {
        let filters = store.advanced_filters.get_untracked();
        let initial = if upper {
            filters.to_date
        } else {
            filters.from_date
        };
        let value = signal(initial.map(|date| date.to_string()).unwrap_or_default());
        chrome(114.0)
            .placeholder(tr(h::HistoryWindows_Date_placeholder))
            .value(move || value.get())
            .on_change(move |input: &str| {
                value.set(input.to_owned());
                let parsed = chrono::NaiveDate::parse_from_str(input, "%Y-%m-%d").ok();
                store.set_history_advanced(|query| {
                    if upper {
                        query.to_date = parsed;
                    } else {
                        query.from_date = parsed;
                    }
                });
            })
    };
    view()
        .p_2()
        .gap_1()
        .child(text(tr(h::HistoryWindows_Advanced_filters)).text_size(px(12.0)))
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(field(
                    tr(h::HistoryWindows_URL),
                    |query| &query.url,
                    |query, value| query.url = value,
                ))
                .child(field(
                    tr(h::HistoryWindows_All_types),
                    |query| &query.kind,
                    |query, value| query.kind = value,
                ))
                .child(field(
                    tr(h::HistoryWindows_All_hosts),
                    |query| &query.host,
                    |query, value| query.host = value,
                ))
                .child(text(tr(h::HistoryWindows_Date_range)).text_size(px(12.0)))
                .child(date(false))
                .child(date(true))
                .child(sharex_nsh_ui::choice_chip(
                    t,
                    tr(h::HistoryWindows_Hide_missing_files),
                    move || {
                        store
                            .advanced_filters
                            .with(|query| query.hide_missing_files)
                    },
                    move || {
                        store.set_history_advanced(|query| {
                            query.hide_missing_files = !query.hide_missing_files
                        })
                    },
                )),
        )
}

fn open_history_edit(store: AppStore, id: i64, modal: Signal<Option<HistoryModal>>) {
    let item = store
        .history_items
        .with_untracked(|items| items.iter().find(|item| item.id == id).cloned());
    if let Some(item) = item {
        modal.set(Some(HistoryModal::Edit {
            id,
            date: item
                .date_time
                .as_ref()
                .map(sharex_history::format_date)
                .unwrap_or_default(),
            tags_text: dialogs::format_tags(&item.tags),
            file_name: item.file_name,
            file_path: item.file_path,
            kind: item.kind,
            host: item.host,
            url: item.url,
            thumbnail_url: item.thumbnail_url,
            deletion_url: item.deletion_url,
            shortened_url: item.shortened_url,
        }));
    }
}

fn append_history_menu(
    items: &mut Vec<nsh_core::element::desktop::MenuItem>,
    store: AppStore,
    task_id: u64,
    modal: Signal<Option<HistoryModal>>,
) {
    use nsh_core::element::desktop::MenuItem;
    let Some(id) = store.history_row_id(task_id) else {
        return;
    };
    items.push(MenuItem::separator());
    items.push(
        MenuItem::new(tr(h::HistoryWindows_Toggle_favorite))
            .on_select(move || store.toggle_history_favorite(id)),
    );
    items.push(
        MenuItem::new(tr(h::HistoryWindows_Edit_item))
            .on_select(move || open_history_edit(store, id, modal)),
    );
    items.push(
        MenuItem::new(tr(h::HistoryWindows_Rename_file)).on_select(move || {
            if let Some(item) = store
                .history_items
                .with_untracked(|items| items.iter().find(|item| item.id == id).cloned())
                && !item.file_path.is_empty()
            {
                modal.set(Some(HistoryModal::Prompt {
                    title: tr(h::HistoryWindow_RenameFile).to_owned(),
                    message: tr(h::HistoryWindow_EnterNewFileName).to_owned(),
                    confirm_label: tr(h::HistoryWindow_Rename).to_owned(),
                    value: Some(sharex_core::files::file_stem(&item.file_path)),
                    action: PromptAction::Rename(id),
                    error: None,
                }));
            }
        }),
    );
}

fn history_modals(store: AppStore, modal: Signal<Option<HistoryModal>>) -> impl IntoElement {
    dynamic(move || {
        let image_history = store.view_mode.get() == TaskViewMode::ThumbnailView;
        dialogs::history_modal_overlay(
            store.theme,
            modal,
            image_history,
            move |folder, images_only, skip_duplicates| {
                modal.update(|current| {
                    if let Some(HistoryModal::Import {
                        importing, status, ..
                    }) = current
                    {
                        *importing = true;
                        status.clear();
                    }
                });
                store.import_history_folder(folder, images_only, skip_duplicates, move |result| {
                    let status = match result {
                        Ok(count) => sharex_nsh_history::format_count(
                            tr(h::HistoryWindow_SuccessfullyImportedFilesFormat), count,
                        ),
                        Err(error) => error,
                    };
                    if matches!(modal.try_get(), Some(Some(HistoryModal::Import { .. }))) {
                        modal.update(|current| {
                            if let Some(HistoryModal::Import { importing, status: message, .. }) = current {
                                *importing = false;
                                *message = status;
                            }
                        });
                    }
                });
            },
            move |remember_search, remember_window, below| {
                let mut settings = store.history_settings.get_untracked();
                settings.remember_search_text = remember_search;
                settings.remember_window_state = remember_window;
                settings.preview_below_list = below;
                store.image_preview_location.set(if below {
                    ImagePreviewLocation::Bottom
                } else {
                    ImagePreviewLocation::Side
                });
                if let Some(save) = store.history_services().on_save_history_settings {
                    save(settings);
                }
            },
            move |settings| {
                store.thumbnail_size.set(settings.thumbnail_size);
                store.set_history_advanced(|filters| {
                    filters.hide_missing_files = settings.filter_missing_files
                });
                if let Some(save) = store.history_services().on_save_image_settings {
                    save(settings);
                }
            },
            move |id,
                  file_name,
                  file_path,
                  kind,
                  host,
                  url,
                  thumbnail_url,
                  deletion_url,
                  shortened_url,
                  tags| {
                let previous = store
                    .history_items
                    .with_untracked(|items| items.iter().find(|item| item.id == id).cloned());
                if let Some(previous) = previous {
                    store.update_history_item(sharex_history::HistoryItem {
                        id,
                        file_name,
                        file_path,
                        kind,
                        host,
                        url,
                        thumbnail_url,
                        deletion_url,
                        shortened_url,
                        tags: dialogs::parse_tags(&tags),
                        date_time: previous.date_time,
                    });
                }
            },
            move |action, value| match action {
                PromptAction::Rename(id) => {
                    let item = store
                        .history_items
                        .with_untracked(|items| items.iter().find(|item| item.id == id).cloned());
                    let Some(mut item) = item else { return };
                    let name = value.unwrap_or_default().trim().to_owned();
                    if name.is_empty()
                        || name.contains(['/', '\\'])
                        || matches!(name.as_str(), "." | "..")
                    {
                        return;
                    }
                    store.edit_history(move || {
                            let old = PathBuf::from(&item.file_path);
                            let name = old.extension().map_or(name.clone(), |extension| {
                                format!("{name}.{}", extension.to_string_lossy())
                            });
                            let new = old.with_file_name(name);
                            if old != new {
                                sharex_core::sys::rename_no_replace(&old, &new)?;
                            }
                            item.file_name = new
                                .file_name()
                                .unwrap_or_default()
                                .to_string_lossy()
                                .into_owned();
                            item.file_path = new.to_string_lossy().into_owned();
                        Ok(item)
                    }, move |result| match result {
                        Ok(()) => { modal.try_set(None); }
                        Err(error) => {
                            if matches!(modal.try_get(), Some(Some(HistoryModal::Prompt { .. }))) {
                                modal.update(|current| {
                                    if let Some(HistoryModal::Prompt { error: message, .. }) = current {
                                        *message = Some(error);
                                    }
                                });
                            }
                        }
                    });
                }
                PromptAction::Delete { ids, files } => {
                    store.delete_history_items(ids, files);
                    modal.set(None);
                }
                PromptAction::OpenFile(path) => {
                    crate::flow_diagnostics::open_existing_file(store, Path::new(&path));
                    modal.set(None);
                }
                PromptAction::EditTag(id) => {
                    let item = store
                        .history_items
                        .with_untracked(|items| items.iter().find(|item| item.id == id).cloned());
                    if let Some(mut item) = item {
                        item.set_tag(value.as_deref().unwrap_or_default());
                        store.update_history_item(item);
                    }
                    modal.set(None);
                }
            },
        )
    })
}

/// GPUI `hotkey_panel` + quick capture buttons when the task list is empty.
fn empty_hotkey_panel(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let rows = move || {
        let mut list = view().gap_1();
        for (idx, h) in store
            .hotkeys
            .get()
            .into_iter()
            .enumerate()
            .filter(|(_, h)| h.hotkey_info.is_valid())
        {
            let ok = store.is_hotkey_registered(idx);
            list = list.child(
                view()
                    .flex_row()
                    .items_center()
                    .gap_3()
                    .py_1()
                    .px_2()
                    .border_t_1()
                    .border_color(move || t.border())
                    .child(
                        view()
                            .text_color(move || {
                                if ok {
                                    t.accent()
                                } else {
                                    Rgba8::rgb(0xC65F5F).to_hsla()
                                }
                            })
                            .child(sharex_nsh_ui::icon(
                                if ok { i::CIRCLE_CHECK } else { i::CIRCLE_X },
                                15.0,
                            )),
                    )
                    .child(
                        text(h.hotkey_info.display())
                            .w(px(160.0))
                            .text_size(px(13.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(move || t.text_secondary()),
                    )
                    .child(
                        text(h.task_settings.display_name())
                            .flex_1()
                            .text_size(px(13.0))
                            .text_color(move || t.text_secondary()),
                    ),
            );
        }
        list
    };

    view()
        .flex_1()
        .items_center()
        .justify_center()
        .gap_4()
        .child(
            text("ShareX Canary")
                .text_size(px(22.0))
                .font_weight(FontWeight::BOLD)
                .text_color(move || t.text()),
        )
        .child(
            card(t)
                .w(px(530.0))
                .w_full()
                .gap_3()
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .justify_center()
                        .gap_2()
                        .child(
                            view()
                                .text_color(move || t.accent())
                                .child(sharex_nsh_ui::icon(i::KEYBOARD, 20.0)),
                        )
                        .child(
                            text(tr(m::MainWindow_ShareXHotkeys))
                                .text_size(px(18.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || t.text()),
                        ),
                )
                .child(
                    text(tr(m::MainWindow_HotkeyHint))
                        .text_size(px(12.0))
                        .text_color(move || t.text_secondary()),
                )
                .child(scroll().max_h(px(300.0)).child(rows())),
        )
        .child(
            view()
                .flex_row()
                .gap_3()
                .child(action_button(
                    t,
                    tr(sharex_l10n::helpers::HotkeyType_RectangleRegion),
                    ActionVariant::Primary,
                    move || store.open_region_capture(),
                ))
                .child(action_button(
                    t,
                    tr(sharex_l10n::helpers::HotkeyType_PrintScreen),
                    ActionVariant::Secondary,
                    move || store.trigger_fullscreen_capture(),
                )),
        )
}

fn list_with_preview(
    store: AppStore,
    filtered: Memo<Vec<CaptureEntry>>,
    modal: Signal<Option<HistoryModal>>,
) -> impl IntoElement {
    let t = store.theme;
    let show_preview = move || store.image_preview_visibility.get() != ImagePreviewVisibility::Hide;

    let transfers = computed(move || filtered.with(|rows| rows.iter().any(|e| is_working_status(e.task_status))));
    let list_card = move || {
        card(t)
            .flex_1()
            .min_w_0()
            .p_0()
            .gap_0()
            .child(when(
                move || store.show_columns.get(),
                move || list_header(store, transfers),
            ))
            .child(
                list(
                    move || filtered.with(Vec::len),
                    move |at: Position| {
                        let entry = computed(move || filtered.with(|v| v.get(at.index()).cloned()));
                        task_row_view(store, entry, filtered, modal, transfers)
                    },
                )
                .key_at(move |index| {
                    filtered.with(|entries| entries.get(index).map(|entry| entry.id))
                })
                .load_more_threshold(1.5)
                .on_load_more(move |_: &()| store.load_next_history_page())
                .estimated_item_size(px(26.0))
                .flex_1(),
            )
    };

    let side = move || store.image_preview_location.get() == ImagePreviewLocation::Side;
    view()
        .flex_1()
        .gap_3()
        .child(when(side, move || {
            view()
                .flex_1()
                .flex_row()
                .gap_3()
                .child(list_card())
                .child(when(show_preview, move || {
                    preview_panel(store, modal, true)
                }))
        }))
        .child(when(
            move || !side(),
            move || {
                view()
                    .flex_1()
                    .flex_col()
                    .gap_3()
                    .child(list_card())
                    .child(when(show_preview, move || {
                        preview_panel(store, modal, false)
                    }))
            },
        ))
}

fn list_header(store: AppStore, transfers: Memo<bool>) -> impl IntoElement {
    let t = store.theme;
    dynamic(move || {
        let header = |label: &'static str| text(label).px_1().truncate()
            .text_size(px(12.0)).font_weight(FontWeight::SEMIBOLD)
            .text_color(move || t.text_secondary());
        let mut row = view().h(px(28.0)).flex_row().items_center().overflow_hidden()
            .bg(move || t.bg_toolbar()).border_b_1().border_color(move || t.separator())
            .child(view().flex_none().w(px(STATUS_ICON_WIDTH)))
            .child(header(tr(m::TaskListView_Filename)).flex_1().min_w_0())
            .child(header(tr(m::TaskListView_Status)).w(px(82.0)).flex_none())
            .child(header(tr(h::HistoryWindows_Date)).w(px(128.0)).flex_none());
        if transfers.get() {
            for key in [m::TaskListView_Progress, m::TaskListView_Speed, m::TaskListView_Elapsed, m::TaskListView_Remaining] {
                row = row.child(header(tr(key)).w(px(65.0)).flex_none());
            }
        }
        row.child(header(tr(m::TaskListView_URL)).flex_1().min_w_0())
    })
}

fn task_row_view(
    store: AppStore,
    entry: Memo<Option<CaptureEntry>>,
    filtered: Memo<Vec<CaptureEntry>>,
    modal: Signal<Option<HistoryModal>>,
    transfers: Memo<bool>,
) -> impl IntoElement {
    let t = store.theme;
    let cells = computed(move || {
        let bin = store.binary_units.get();
        entry.get().map(|e| {
            let c = row_cells(&e, bin);
            (e, c)
        })
    });
    let selected = move || {
        entry
            .get()
            .is_some_and(|e| store.is_task_selected(e.id))
    };

    view()
        .w_full()
        .h(px(26.0))
        .overflow_hidden()
        .flex_row()
        .items_center()
        .border_b_1()
        .border_color(move || t.separator())
        .bg(move || {
            if selected() {
                t.accent()
            } else {
                Hsla::transparent_black()
            }
        })
        .on_press(move |e: &PressEvent| {
            if let Some(item) = entry.get() {
                let ids: Vec<u64> = filtered.with_untracked(|v| v.iter().map(|x| x.id).collect());
                let ctrl = e.modifiers.ctrl || e.modifiers.cmd;
                store.select_task_with_modifiers(item.id, &ids, ctrl, e.modifiers.shift);
                if e.clicks >= 2 {
                    let mut parser = sharex_core::name_parser::NameParser::new(
                        sharex_core::name_parser::NameParserType::Default,
                    );
                    main_task_menu::run_command(
                        store,
                        main_task_menu::Command::TryOpen,
                        &[item],
                        &mut parser,
                    );
                }
            }
        })
        .on_context_menu(move |e: &ContextMenuEvent| {
            if let Some(item) = entry.get() {
                store.right_select_task(item.id);
                let sel = store.selected_entries();
                let nodes = build_nodes_for_store(store, &sel);
                let mut items = nodes_to_menu_items(store, nodes, sel);
                append_history_menu(&mut items, store, item.id, modal);
                let _ = popup_menu_at(items, e.page_position);
            }
        })
        .child(
            view()
                .w(px(STATUS_ICON_WIDTH)).flex_none()
                .items_center()
                .justify_center()
                .text_color(move || {
                    if selected() {
                        t.accent_fg()
                    } else if cells
                        .get()
                        .is_some_and(|(e, _)| e.task_status == TaskStatus::Failed)
                    {
                        Rgba8::rgb(0xC65F5F).to_hsla()
                    } else {
                        t.text_secondary()
                    }
                })
                .child(dynamic(move || {
                    sharex_nsh_ui::icon(
                        cells
                            .get()
                            .map(|(_, c)| c.status_icon)
                            .unwrap_or(i::CIRCLE_CHECK),
                        13.0,
                    )
                })),
        )
        .child(list_cell(
            t,
            move || {
                cells
                    .get()
                    .map(|(entry, _)| {
                        let name = entry_title(&entry);
                        if entry_file_missing(store, &entry) {
                            format!("{name} · {}", tr(m::MainWindow_MissingFile))
                        } else {
                            name
                        }
                    })
                    .unwrap_or_default()
            },
            None::<fn() -> f32>,
            selected,
            true,
        ))
        .child(list_cell(
            t,
            move || cells.get().map(|(_, c)| c.status).unwrap_or_default(),
            Some(|| 82.0),
            selected,
            false,
        ))
        .child(list_cell(t, move || entry.with(|entry| entry.as_ref()
            .map(|e| e.started.format("%Y-%m-%d %H:%M").to_string()).unwrap_or_default()),
            Some(|| 128.0), selected, false))
        .child(when(move || transfers.get(), move || {
            let value = move |pick: fn(RowCells) -> String| cells.get()
                .filter(|(entry, _)| entry.task_status != TaskStatus::History)
                .map(|(_, cells)| pick(cells)).unwrap_or_default();
            view().flex_none().flex_row()
                .child(list_cell(t, move || value(|c| c.progress), Some(|| 65.0), selected, false))
                .child(list_cell(t, move || value(|c| c.speed), Some(|| 65.0), selected, false))
                .child(list_cell(t, move || value(|c| c.elapsed), Some(|| 65.0), selected, false))
                .child(list_cell(t, move || value(|c| c.remaining), Some(|| 65.0), selected, false))
        }))
        .child(list_cell(
            t,
            move || cells.get().map(|(_, c)| c.url).unwrap_or_default(),
            None::<fn() -> f32>,
            selected,
            false,
        ))
}

fn list_cell(
    t: ShareXTheme,
    value: impl Fn() -> String + Copy + 'static,
    width: Option<impl Fn() -> f32 + Copy + 'static>,
    selected: impl Fn() -> bool + Copy + 'static,
    primary: bool,
) -> View {
    let base = view().min_w_0().overflow_hidden().px_1().child(
        text(value).w_full().min_w_0().truncate()
            .text_size(px(12.0))
            .text_color(move || {
                if selected() {
                    t.accent_fg()
                } else if primary {
                    t.text()
                } else {
                    t.text_secondary()
                }
            }),
    );
    match width {
        Some(w) => base.w(move || px(w())).flex_none(),
        None => base.flex_1(),
    }
}

fn thumbnail_grid(
    store: AppStore,
    filtered: Memo<Vec<CaptureEntry>>,
    modal: Signal<Option<HistoryModal>>,
) -> impl IntoElement {
    let columns = signal(1u32);
    let size = store.thumbnail_size.get_untracked();
    let width = (size.width.max(96) as f32).min(300.0) + 30.0;
    let height = (size.height.max(72) as f32).min(240.0) + 45.0;
    view()
        .flex_1()
        .min_w_0()
        .on_layout(move |bounds: &nsh_core::geometry::Bounds<Points>| {
            let count = (bounds.size.width.0 / width).floor().max(1.0) as u32;
            if columns.get_untracked() != count {
                columns.set(count);
            }
        })
        .child(
            list(
                move || filtered.with(Vec::len),
                move |at: Position| {
                    let entry = computed(move || filtered.with(|entries| entries.get(at.index()).cloned()));
                    let id = computed(move || entry.with(|entry| entry.as_ref().map(|entry| entry.id)));
                    dynamic(move || {
                        let Some(current) = id.get() else {
                            return view().into_element();
                        };
                        let item = computed(move || entry.with(|entry| entry.as_ref()
                            .filter(|entry| entry.id == current).cloned()));
                        thumbnail_card(store, item, current, filtered, store.theme, modal).into_element()
                    })
                },
            )
            .columns(move || columns.get())
            .row_gap(px(10.0))
            .column_gap(px(10.0))
            .estimated_item_size(px(height))
            .load_more_threshold(1.5)
            .on_load_more(move |_: &()| store.load_next_history_page())
            .flex_1(),
        )
}

fn thumbnail_card(
    store: AppStore,
    item: Memo<Option<CaptureEntry>>,
    id: u64,
    filtered: Memo<Vec<CaptureEntry>>,
    t: ShareXTheme,
    modal: Signal<Option<HistoryModal>>,
) -> impl IntoElement {
    let sz = store.thumbnail_size.get_untracked();
    let card_w = (sz.width.max(96) as f32).min(300.0);
    let card_h = (sz.height.max(72) as f32).min(240.0);
    let selected = move || store.is_task_selected(id);
    let title_top = move || store.thumbnail_title_location.get() == ThumbnailTitleLocation::Top;

    let thumb = move || item.with(|entry| {
        entry.as_ref().map_or(Thumb::Unavailable, |entry| {
            history_image(store, entry, Some((card_w as u32, card_h as u32)))
        })
    });
    let title_bar = move || {
        view()
            .w_full()
            .min_w_0()
            .h(px(22.0))
            .overflow_hidden()
            .flex_row()
            .items_center()
            .gap_1()
            .px_1()
            .child(
                text(move || item.with(|entry| entry.as_ref().map(entry_title).unwrap_or_default()))
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(12.0))
                    .text_color(move || t.text()),
            )
            .child(when(move || matches!(thumb(), Thumb::Missing), move || {
                view()
                    .flex_none()
                    .max_w(px(card_w * 0.48))
                    .px_1()
                    .py(px(1.0))
                    .rounded(px(3.0))
                    .bg(move || t.bg_toolbar())
                    .border_1()
                    .border_color(move || t.border())
                    .overflow_hidden()
                    .child(
                        text(tr(m::MainWindow_MissingFile))
                            .truncate()
                            .text_size(px(10.0))
                            .text_color(move || t.text_secondary()),
                    )
            }))
    };
    let image_box = view()
        .w(px(card_w))
        .h(px(card_h))
        .self_center()
        .overflow_hidden()
        .rounded(px(4.0))
        .bg(move || t.bg_main())
        .items_center()
        .justify_center()
        .relative()
        .child(dynamic(move || match thumb() {
            Thumb::Ready { src, width, height } => {
                let scale = (card_w / width.max(1) as f32).min(card_h / height.max(1) as f32).min(1.0);
                nsh_image(src).w(px(width as f32 * scale)).h(px(height as f32 * scale)).into_element()
            }
            _ => view().text_color(move || t.text_secondary())
                .child(sharex_nsh_ui::icon(item.with(|entry| entry.as_ref().map(placeholder_icon)).unwrap_or(i::HISTORY), 36.0))
                .into_element(),
        }))
        .child(when(
            move || {
                item.with(|entry| entry.as_ref().is_some_and(|e| is_working_status(e.task_status) && e.progress.is_some()))
            },
            move || {
                let pct = item
                    .get()
                    .and_then(|entry| entry.progress)
                    .map(|p| (p.percentage() / 100.0).clamp(0.0, 1.0) as f32)
                    .unwrap_or(0.0);
                view()
                    .absolute()
                    .bottom_1()
                    .left_1()
                    .right_1()
                    .h(px(4.0))
                    .bg(move || t.border())
                    .child(view().h_full().w(px(card_w * pct)).bg(move || t.accent()))
            },
        ))
        .child(when(
            move || store.combine_drag_target.get() == Some(id),
            move || combine_overlay(store, id, t),
        ));

    view()
        .w_full()
        .min_w_0()
        .overflow_hidden()
        .p_2()
        .gap_1()
        .rounded(px(6.0))
        .border_1()
        .bg(move || {
            if selected() {
                Hsla { a: 0.15, ..t.accent() }
            } else {
                t.control_bg()
            }
        })
        .border_color(move || {
            if selected() {
                t.accent_border()
            } else {
                t.border()
            }
        })
        .drag_value(DragValue::new(id))
        .on_drag_enter(move |e: &DragEvent| {
            if let Some(&src_id) = e.value.downcast_ref::<u64>()
                && src_id != id
                && store.can_combine_tasks(src_id, id)
            {
                store.combine_drag_source.set(Some(src_id));
                store.combine_drag_target.set(Some(id));
            }
        })
        .on_drag_over(move |e: &DragEvent| {
            if store.combine_drag_target.get_untracked() == Some(id) {
                let orient = if e.position.x < Points(card_w * 0.5) {
                    ImageCombinerOrientation::Horizontal
                } else {
                    ImageCombinerOrientation::Vertical
                };
                store.combine_drag_zone.set(Some(orient));
            }
        })
        .on_drag_leave(move |_: &DragEvent| {
            if store.combine_drag_target.get_untracked() == Some(id) {
                store.combine_drag_target.set(None);
                store.combine_drag_zone.set(None);
            }
        })
        .on_drop(move |_: &DragEvent| {
            if let (Some(src), Some(orient)) = (
                store.combine_drag_source.get_untracked(),
                store.combine_drag_zone.get_untracked(),
            ) && store.combine_drag_target.get_untracked() == Some(id)
            {
                store.combine_task_ids(src, id, orient);
            }
            store.combine_drag_source.set(None);
            store.combine_drag_target.set(None);
            store.combine_drag_zone.set(None);
        })
        .on_press(move |e: &PressEvent| {
            let ids: Vec<u64> = filtered.with_untracked(|v| v.iter().map(|x| x.id).collect());
            let ctrl = e.modifiers.ctrl || e.modifiers.cmd;
            store.select_task_with_modifiers(id, &ids, ctrl, e.modifiers.shift);
            if !ctrl && !e.modifiers.shift && e.clicks >= 2 {
                if let Some(entry) = item.get() {
                    run_thumbnail_click(store, entry);
                }
            }
        })
        .on_context_menu(move |e: &ContextMenuEvent| {
            store.right_select_task(id);
            let sel = store.selected_entries();
            let nodes = build_nodes_for_store(store, &sel);
            let mut items = nodes_to_menu_items(store, nodes, sel);
            append_history_menu(&mut items, store, id, modal);
            let _ = popup_menu_at(items, e.page_position);
        })
        .child(when(move || store.show_thumbnail_title.get() && title_top(), title_bar))
        .child(image_box)
        .child(when(move || store.show_thumbnail_title.get() && !title_top(), title_bar))
}

fn run_thumbnail_click(store: AppStore, entry: CaptureEntry) {
    let action = store.thumbnail_click_action.get_untracked();
    let mut parser = sharex_core::name_parser::NameParser::new(
        sharex_core::name_parser::NameParserType::Default,
    );
    let cmd = match action {
        ThumbnailViewClickAction::Default | ThumbnailViewClickAction::OpenFile => {
            Some(main_task_menu::Command::Open(OpenItem::File))
        }
        ThumbnailViewClickAction::OpenImageViewer => {
            Some(main_task_menu::Command::Open(OpenItem::File))
        }
        ThumbnailViewClickAction::OpenFolder => {
            Some(main_task_menu::Command::Open(OpenItem::Folder))
        }
        ThumbnailViewClickAction::OpenURL => {
            Some(main_task_menu::Command::Open(OpenItem::Url))
        }
        ThumbnailViewClickAction::EditImage => Some(main_task_menu::Command::EditImage),
        ThumbnailViewClickAction::Select => None,
    };
    if let Some(cmd) = cmd {
        main_task_menu::run_command(store, cmd, &[entry], &mut parser);
    }
}

fn combine_overlay(store: AppStore, _id: u64, t: ShareXTheme) -> View {
    let zone = move |orient: ImageCombinerOrientation, glyph: &'static str, label: &'static str| {
        let over = move || store.combine_drag_zone.get() == Some(orient);
        view()
            .flex_1()
            .h_full()
            .rounded(px(4.0))
            .border_1()
            .border_color(move || t.accent_border())
            .bg(move || {
                if over() {
                    t.accent()
                } else {
                    Rgba8::argb(0xCC2B2B2B).to_hsla()
                }
            })
            .items_center()
            .justify_center()
            .gap_1()
            .child(
                view()
                    .text_color(move || {
                        if over() {
                            t.accent_fg()
                        } else {
                            Rgba8::WHITE.to_hsla()
                        }
                    })
                    .child(sharex_nsh_ui::icon(glyph, 18.0)),
            )
            .child(
                text(label)
                    .text_size(px(11.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(move || {
                        if over() {
                            t.accent_fg()
                        } else {
                            Rgba8::WHITE.to_hsla()
                        }
                    }),
            )
    };
    view()
        .absolute()
        .inset_0()
        .p_2()
        .gap_1()
        .rounded(px(4.0))
        .bg(Rgba8::argb(0xE61B1B1B).to_hsla())
        .child(
            text(tr(m::MainWindow_CombineImages))
                .text_size(px(12.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(Rgba8::WHITE.to_hsla()),
        )
        .child(
            view()
                .flex_1()
                .flex_row()
                .gap_1()
                .child(zone(
                    ImageCombinerOrientation::Horizontal,
                    i::COLUMNS,
                    tr(m::MainWindow_Horizontal),
                ))
                .child(zone(
                    ImageCombinerOrientation::Vertical,
                    i::ROWS,
                    tr(m::MainWindow_Vertical),
                )),
        )
}

/// Drop overlay drawn over the main window when files or text/links are dragged over it.
pub fn drop_overlay(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    when(
        move || store.drop_overlay_kind.get().is_some(),
        move || {
            let kind = store.drop_overlay_kind.get().unwrap_or(DropKind::Files);
            let (title, desc) = overlay_text(kind);
            view()
                .absolute()
                .inset_0()
                .bg(hsla(0.0, 0.0, 0.05, 0.72))
                .items_center()
                .justify_center()
                .child(
                    card(t)
                        .w(px(440.0))
                        .p_6()
                        .items_center()
                        .gap_3()
                        .border_color(move || t.accent_border())
                        .child(
                            view()
                                .text_color(move || t.accent())
                                .child(sharex_nsh_ui::icon(i::UPLOAD, 42.0)),
                        )
                        .child(
                            text(title)
                                .text_size(px(20.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || t.text()),
                        )
                        .child(
                            text(desc)
                                .text_size(px(13.0))
                                .text_color(move || t.text_secondary()),
                        ),
                )
        },
    )
}

/// Whether the file delete confirmation is open for the task list, or for a file from the toast.
pub(crate) fn delete_confirm_open(store: AppStore, from_toast: bool) -> bool {
    store.delete_confirm_open.get() && store.delete_confirm_file.with(|file| file.is_some()) == from_toast
}

/// File delete confirmation dialog (`ConfirmFileDelete` with "Don't remind me again"). The toast's has no parent: the
/// main window may be hidden in the tray while a toast shows.
pub fn delete_confirm_dialog(store: AppStore, from_toast: bool) -> impl IntoElement {
    let t = store.theme;
    let mut dialog = app_window().id(if from_toast { "delete-toast-file-confirm" } else { "delete-file-confirm" });
    if !from_toast {
        dialog = dialog.parent("main");
    }
    dialog
        .kind(WindowKind::Dialog)
        .default_size(size(px(440.0), px(190.0)))
        .title(move || { let _ = store.theme.language.get(); format!(
            "ShareX - {}",
            tr(m::MainForm_tsmiDeleteSelectedFile_Click_File_delete_confirmation)
        ) })
        .open(move || delete_confirm_open(store, from_toast))
        .on_open_change(move |c| {
            if !c.open {
                store.delete_confirm_open.set(false);
            }
        })
        .content(move || {
            view()
                .flex_1()
                .p_5()
                .gap_4()
                .bg(move || t.bg_main())
                .child(
                    text(tr(
                        m::MainForm_tsmiDeleteSelectedFile_Click_Do_you_really_want_to_delete_this_file_,
                    ))
                    .text_size(px(14.0))
                    .text_color(move || t.text()),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(
                            switch()
                                .accessibility_label(tr(m::FileDeleteConfirmation_DontRemindAgain))
                                .checked(move || store.delete_confirm_dont_remind.get())
                                .on_change(move |&v: &bool| store.delete_confirm_dont_remind.set(v))
                                .w(px(36.0))
                                .h(px(20.0))
                                .rounded(px(10.0))
                                .p(px(2.0))
                                .bg(move || {
                                    if store.delete_confirm_dont_remind.get() {
                                        t.accent()
                                    } else {
                                        t.control_border()
                                    }
                                })
                                .child(
                                    view()
                                        .size(px(16.0))
                                        .rounded(px(8.0))
                                        .bg(move || t.bg_main()),
                                ),
                        )
                        .child(
                            text(tr(m::FileDeleteConfirmation_DontRemindAgain))
                                .text_size(px(13.0))
                                .text_color(move || t.text_secondary()),
                        ),
                )
                .child(view().flex_1())
                .child(
                    view()
                        .flex_row()
                        .justify_end()
                        .gap_2()
                        .child(action_button(
                            t,
                            "No",
                            ActionVariant::Secondary,
                            move || store.delete_confirm_open.set(false),
                        ))
                        .child(action_button(
                            t,
                            "Yes",
                            ActionVariant::Primary,
                            move || {
                                let (delete, disable_confirm) = main_task_menu::file_delete_answer(
                                    true,
                                    store.delete_confirm_dont_remind.get_untracked(),
                                );
                                store.delete_confirm_open.set(false);
                                if disable_confirm {
                                    crate::store_settings::update_app_config(|cfg| {
                                        cfg.show_file_delete_confirmation = false;
                                    });
                                }
                                if delete {
                                    if let Some(path) = store.delete_confirm_file.get_untracked() {
                                        main_task_menu::delete_file(store, path);
                                    } else {
                                        let ids = store.delete_confirm_ids.get_untracked();
                                        execute_delete_files(store, &ids);
                                    }
                                }
                            },
                        )),
                )
        })
}

pub fn clear_view_dialog(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let cancel = move || store.pending_clear.set(Vec::new());
    app_window()
        .id("clear-view-confirm")
        .kind(WindowKind::Dialog)
        .parent("main")
        .default_size(size(px(480.0), px(190.0)))
        .title(move || tr(m::Confirmation))
        .open(move || !store.pending_clear.with(Vec::is_empty))
        .on_open_change(move |c| {
            if !c.open {
                cancel();
            }
        })
        .content(move || {
            view()
                .flex_1()
                .p_5()
                .gap_4()
                .bg(move || t.bg_main())
                .child(text(tr(m::MainWindow_ClearViewConfirmation)).text_color(move || t.text()))
                .child(view().flex_1())
                .child(
                    view()
                        .flex_row()
                        .justify_end()
                        .gap_2()
                        .child(action_button(t, tr(m::ApplicationSettingsWindow_Cancel), ActionVariant::Secondary, cancel))
                        .child(action_button(t, tr(m::DestinationRoutesWindow_Clear), ActionVariant::Primary,
                            move || store.confirm_clear_view())),
                )
        })
}

/// Remote S3 delete confirmation dialog.
pub fn delete_remote_confirm_dialog(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    app_window()
        .id("delete-remote-confirm")
        .kind(WindowKind::Dialog)
        .parent("main")
        .default_size(size(px(440.0), px(170.0)))
        .title(move || { let _ = store.theme.language.get(); format!("ShareX - {}", tr(m::MainWindow_RemoteDeletion)) })
        .open(move || store.delete_remote_confirm_open.get())
        .on_open_change(move |c| {
            if !c.open {
                store.delete_remote_confirm_open.set(false);
            }
        })
        .content(move || {
            view()
                .flex_1()
                .p_5()
                .gap_4()
                .bg(move || t.bg_main())
                .child(
                    text(tr(m::MainWindow_DeleteItemRemotelyConfirmation))
                        .text_size(px(14.0))
                        .text_color(move || t.text()),
                )
                .child(view().flex_1())
                .child(
                    view()
                        .flex_row()
                        .justify_end()
                        .gap_2()
                        .child(action_button(
                            t,
                            "No",
                            ActionVariant::Secondary,
                            move || store.delete_remote_confirm_open.set(false),
                        ))
                        .child(action_button(
                            t,
                            "Yes",
                            ActionVariant::Primary,
                            move || {
                                store.delete_remote_confirm_open.set(false);
                                if let Some(url) = store.delete_remote_url.get_untracked() {
                                    store.delete_remote_s3_object(url);
                                }
                            },
                        )),
                )
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, url: Option<&str>) -> CaptureEntry {
        CaptureEntry {
            id: 1,
            label: name.to_owned(),
            dimensions: "100×100".to_owned(),
            status: "Done".to_owned(),
            task_status: TaskStatus::Completed,
            path: Some(format!("/tmp/{name}")),
            url: url.map(str::to_owned),
            shortened_url: None,
            thumbnail_url: None,
            deletion_url: None,
            thumbnail_file: None,
            error: None,
            host: String::new(),
            data_kind: DataKind::Image,
            started: chrono::Local::now(),
            progress: None,
            upload_cancel: None,
            downloading: false,
            upload_result: None,
            image_preview: None,
        }
    }

    #[test]
    fn task_order_follows_show_most_recent_task_first() {
        #[component]
        fn OrderProbe() -> impl IntoElement {
            let store = AppStore::with_history(false);
            // Entries are kept newest first, as every insert puts the new task at the front.
            let rows = [2, 1].map(|id| CaptureEntry { id, ..entry(&format!("shot {id}"), None) });
            store.entries.set(rows.to_vec());
            let ids = || visible_entries(store).iter().map(|e| e.id).collect::<Vec<_>>();
            // Newest first by default.
            assert_eq!(ids(), [2, 1]);
            store.set_most_recent_task_first(false);
            assert_eq!(ids(), [1, 2]);
            store.set_most_recent_task_first(true);
            assert_eq!(ids(), [2, 1]);
            text("order-checked")
        }

        crate::store_settings::set_headless_for_tests(true);
        let mut app = nsh_testing::Headless::start(nsh_engine::EngineConfig::new(nsh_engine::Root::of::<OrderProbe>())).unwrap();
        app.wait_for("order-checked").unwrap();
    }

    #[test]
    fn search_and_filter_match_gpui_rules() {
        let img = entry("firefox_shot.png", Some("https://i.example/a.png"));
        let vid = entry("clip.mp4", None);
        let gif = entry("anim.GIF", None);

        assert!(matches_task(&img, &normalize_query("  FIREFOX "), TaskFilter::All));
        assert!(matches_task(&img, "", TaskFilter::Images));
        assert!(!matches_task(&vid, "", TaskFilter::Images));
        assert!(matches_task(&vid, "", TaskFilter::Videos));
        assert!(matches_task(&gif, "", TaskFilter::Videos));
        assert!(!matches_task(&gif, "", TaskFilter::Images));
    }

    #[test]
    fn size_string_and_time_span_match_reference() {
        assert_eq!(size_string(999, false), "999 B");
        assert_eq!(size_string(1000, false), "1.00 KB");
        assert_eq!(size_string(1024, true), "1.00 KiB");
        assert_eq!(proper_time_span(Duration::from_secs(65)), "01:05");
        assert_eq!(proper_time_span(Duration::from_secs(3665)), "1:01:05");
    }

    #[test]
    fn status_labels_cover_all_task_states() {
        let mut e = entry("a.png", None);
        for (st, expected) in [
            (TaskStatus::InQueue, m::TaskListView_InQueue),
            (TaskStatus::Preparing, m::UploadTask_Prepare_Starting),
            (TaskStatus::Stopping, m::UploadTask_Stop_Stopping),
            (TaskStatus::Stopped, m::UploadTask_OnUploadCompleted_Stopped),
            (TaskStatus::Failed, m::TaskManager_task_UploadCompleted_Error),
            (TaskStatus::Completed, m::UploadTask_OnUploadCompleted_Done),
            (TaskStatus::History, m::TaskListView_History),
        ] {
            e.task_status = st;
            assert_eq!(status_text(&e), tr(expected));
        }
    }

    #[test]
    fn preview_fit_size_constrains_images_with_aspect_ratio() {
        let (max_w, max_h) = (274.0, 320.0);

        let (w1, h1) = preview_fit_size(480, 320, max_w, max_h);
        assert!(w1 <= max_w && h1 <= max_h);
        assert!((w1 - 274.0).abs() < 0.01);
        assert!(((w1 / h1) - (480.0 / 320.0)).abs() < 0.01);

        let (w2, h2) = preview_fit_size(1920, 1080, max_w, max_h);
        assert!(w2 <= max_w && h2 <= max_h);
        assert!((w2 - 274.0).abs() < 0.01);
        assert!(((w2 / h2) - (1920.0 / 1080.0)).abs() < 0.01);

        let (w3, h3) = preview_fit_size(400, 1000, max_w, max_h);
        assert!(w3 <= max_w && h3 <= max_h);
        assert!((h3 - 320.0).abs() < 0.01);
        assert!((w3 - 128.0).abs() < 0.01);
        assert!(((w3 / h3) - (400.0 / 1000.0)).abs() < 0.01);

        let (w4, h4) = preview_fit_size(64, 64, max_w, max_h);
        assert_eq!((w4, h4), (64.0, 64.0));
    }

    /// `ShowThumbnailTitle` on the drawn cards: with it off the title goes from either place and the card closes up
    /// around the picture, also for cards already on screen.
    #[test]
    fn thumbnail_cards_close_up_without_their_title() {
        #[component]
        fn GridProbe() -> impl IntoElement {
            let store = AppStore::with_history(false);
            let rows = [2, 1].map(|id| CaptureEntry { id, path: None, ..entry(&format!("shot {id}"), None) });
            store.entries.set(rows.to_vec());
            let show = store.show_thumbnail_title;
            let location = store.thumbnail_title_location;
            view()
                .w_full()
                .h_full()
                .child(action_button(store.theme, "show", ActionVariant::Secondary, move || show.set(true)))
                .child(action_button(store.theme, "hide", ActionVariant::Secondary, move || show.set(false)))
                .child(action_button(store.theme, "top", ActionVariant::Secondary, move || {
                    location.set(ThumbnailTitleLocation::Top)
                }))
                .child(action_button(store.theme, "bottom", ActionVariant::Secondary, move || {
                    location.set(ThumbnailTitleLocation::Bottom)
                }))
                .child(text(move || format!("title {} {:?}", show.get(), location.get())))
                .child(thumbnail_grid(store, computed(move || store.entries.get()), signal(None)))
        }

        crate::store_settings::set_headless_for_tests(true);
        let mut config = nsh_engine::EngineConfig::new(nsh_engine::Root::of::<GridProbe>());
        // One column, so the second card lies under the first.
        config.viewport = Size::new(Points(300.0), Points(900.0));
        let mut app = nsh_testing::Headless::start(config).unwrap();
        app.wait_for("title true Top").unwrap();

        // The two picture boxes (200 x 150 by default), top to bottom.
        let pictures = |app: &nsh_testing::Headless| -> Vec<f32> {
            let mut tops: Vec<f32> = app
                .screen()
                .layout_nodes()
                .iter()
                .filter(|n| n.bounds.size == Size::new(Points(200.0), Points(150.0)))
                .map(|n| n.bounds.origin.y.0)
                .collect();
            tops.sort_by(f32::total_cmp);
            tops
        };
        // The title is 22 high with a gap of 4; without it only the cards' padding, borders and row gap are left.
        let (with_title, without) = (204.0, 178.0);
        for (place, name) in [("top", "Top"), ("bottom", "Bottom")] {
            app.press(&format!("role:button[{place}]")).unwrap();
            for (button, shown, pitch) in [("show", true, with_title), ("hide", false, without), ("show", true, with_title)] {
                app.press(&format!("role:button[{button}]")).unwrap();
                app.wait_for(&format!("title {shown} {name}")).unwrap();
                app.settle();
                assert_eq!(app.screen().count("text:shot 1").unwrap(), usize::from(shown), "{name}, title {shown}");
                let tops = pictures(&app);
                assert_eq!(tops.len(), 2, "{name}, title {shown}: {tops:?}");
                assert!((tops[1] - tops[0] - pitch).abs() < 0.5, "{name}, title {shown}: {tops:?}, expected {pitch} apart");
                if shown {
                    let title = app.screen().layout("text:shot 2").unwrap().expect("title has layout").bounds.origin.y.0;
                    assert_eq!(title < tops[0], place == "top", "{name}: title at {title}, picture at {}", tops[0]);
                }
            }
        }
    }
}
