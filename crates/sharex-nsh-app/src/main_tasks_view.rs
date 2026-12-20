//! Main window task area: TaskBar (search, filter chips, view toggle, Clear), HotkeyPanel (empty state),
//! TaskListView (7 columns + preview pane), ThumbnailView (responsive cards + combine drag/drop),
//! window drop overlay, and delete confirmations.

use nsh_base::{button, input, switch};
use nsh_core::{
    color::hsla,
    desktop::WindowKind,
    element::{DragValue, ImageSrc, Position, desktop::popup_menu_at, desktop::window as app_window, image as nsh_image},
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
use sharex_l10n::{main as m, tr};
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

pub fn normalize_query(text: &str) -> String {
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

pub fn matches_task(entry: &CaptureEntry, query: &str, filter: TaskFilter) -> bool {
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
                        .on_change(move |v: &str| store.task_search_query.set(v.to_owned()))
                        .text_color(move || t.text()),
                )
                .child(when(
                    move || !store.task_search_query.get().is_empty(),
                    move || {
                        button()
                            .accessibility_label(tr(m::MainWindow_ClearSearch))
                            .tooltip(sharex_nsh_ui::styled_tooltip(t, tr(m::MainWindow_ClearSearch)))
                            .on_press(move || store.task_search_query.set(String::new()))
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
                let count = move || {
                    let q = normalize_query(&store.task_search_query.get());
                    store
                        .entries
                        .with(|list| list.iter().filter(|e| matches_task(e, &q, filter)).count())
                };
                let on = move || store.task_filter.get() == filter;
                button()
                    .accessibility_label(label)
                    .on_press(move || store.task_filter.set(filter))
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
                    .child(
                        text(label)
                            .text_size(px(12.0))
                            .text_color(move || if on() { t.accent_fg() } else { t.text_secondary() }),
                    )
                    .child(when(
                        move || count() > 0,
                        move || {
                            text(move || count().to_string())
                                .text_size(px(11.0))
                                .text_color(move || {
                                    if on() {
                                        t.accent_fg()
                                    } else {
                                        t.text_secondary()
                                    }
                                })
                        },
                    ))
            };

            let view_btn = move |mode: TaskViewMode, label: &'static str, icon_key: &'static str| {
                let active = move || store.view_mode.get() == mode;
                button()
                    .accessibility_label(label)
                    .tooltip(sharex_nsh_ui::styled_tooltip(t, label))
                    .on_press(move || store.set_view_mode(mode))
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
                            tr(m::ApplicationSettingsWindow_ThumbnailView),
                            i::GRID,
                        ))
                        .child(view_btn(
                            TaskViewMode::ListView,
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
                                .tooltip(
                                    nsh_base::tooltip()
                                        .px_2()
                                        .py_1()
                                        .rounded(px(6.0))
                                        .bg(move || t.bg_popup())
                                        .border_1()
                                        .border_color(move || t.border())
                                        .child(
                                            text(clear_label)
                                                .text_size(px(12.0))
                                                .text_color(move || t.text()),
                                        ),
                                )
                                .disabled(move || store.entry_count() == 0)
                                .on_press(move || store.clear_all_tasks())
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

/// Full Tasks workspace: TaskBar + HotkeyPanel (when empty) or List/Thumbnail view + Context menu + Drop overlay.
pub fn tasks_workspace(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let filtered = computed(move || {
        let q = normalize_query(&store.task_search_query.get());
        let filter = store.task_filter.get();
        let searching = store.show_task_bar.get() && (!q.is_empty() || filter != TaskFilter::All);
        store.entries.with(|list| {
            list.iter()
                .filter(|e| !searching || matches_task(e, &q, filter))
                .cloned()
                .collect::<Vec<_>>()
        })
    });

    view()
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
        .child(
            view()
                .flex_1()
                .p_3()
                .gap_3()
                .child(when(
                    move || store.entry_count() == 0,
                    move || empty_hotkey_panel(store),
                ))
                .child(when(
                    move || store.entry_count() > 0 && filtered.with(Vec::is_empty),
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
                    move || list_with_preview(store, filtered),
                ))
                .child(when(
                    move || {
                        store.entry_count() > 0
                            && !filtered.with(Vec::is_empty)
                            && store.view_mode.get() == TaskViewMode::ThumbnailView
                    },
                    move || thumbnail_grid(store, filtered),
                )),
        )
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
                    "Capture Region (Print)",
                    ActionVariant::Primary,
                    move || store.open_region_capture(),
                ))
                .child(action_button(
                    t,
                    "Capture Fullscreen (Shift+Print)",
                    ActionVariant::Secondary,
                    move || store.trigger_fullscreen_capture(),
                )),
        )
}

fn list_with_preview(store: AppStore, filtered: Memo<Vec<CaptureEntry>>) -> impl IntoElement {
    let t = store.theme;
    let first_selected = computed(move || {
        let sel = store.selected_task_ids.get();
        let first_id = sel.first().copied()?;
        store
            .entries
            .with(|list| list.iter().find(|e| e.id == first_id).cloned())
    });

    let preview_src = computed(move || {
        let vis = store.image_preview_visibility.get();
        if vis == ImagePreviewVisibility::Hide {
            return None;
        }
        let entry = first_selected.get()?;
        if let Some(ref p) = entry.path {
            let path = Path::new(p);
            if is_image_file(path) && path.is_file() {
                if let Some((cached_id, src, w, h)) = store.preview_decoded.get()
                    && cached_id == entry.id
                {
                    return Some((src, w, h, p.clone()));
                }
                if let Ok(img) = crate::capture_service::load_rgba_image(path) {
                    let (w, h) = (img.width(), img.height());
                    let src = ImageSrc::rgba(w, h, img.into_raw());
                    return Some((src, w, h, p.clone()));
                }
            }
        }
        if let Some((src, w, h)) = entry.image_preview {
            return Some((src, w, h, entry.label));
        }
        None
    });

    let show_preview = move || {
        let vis = store.image_preview_visibility.get();
        match vis {
            ImagePreviewVisibility::Hide => false,
            ImagePreviewVisibility::Show => true,
            ImagePreviewVisibility::Automatic => preview_src.with(Option::is_some),
        }
    };

    let list_card = move || {
        card(t)
            .flex_1()
            .p_0()
            .gap_0()
            .child(when(
                move || store.show_columns.get(),
                move || list_header(store),
            ))
            .child(
                list(
                    move || filtered.with(Vec::len),
                    move |at: Position| {
                        let entry = computed(move || filtered.with(|v| v.get(at.index()).cloned()));
                        task_row_view(store, entry, filtered)
                    },
                )
                .keys(move || {
                    filtered.with(|v| v.iter().map(|e| e.id).collect::<Vec<_>>())
                })
                .estimated_item_size(px(26.0))
                .flex_1(),
            )
    };

    let preview_panel = move || {
        let loc = store.image_preview_location.get();
        let w = store.image_preview_width.get().clamp(140, 600) as f32;
        let h = store.image_preview_height.get().clamp(120, 460) as f32;
        let box_view = card(t)
            .items_center()
            .justify_center()
            .p_2()
            .child(when(
                move || preview_src.with(Option::is_some),
                move || {
                    let (src, iw, ih, path_or_label) = preview_src.get().unwrap();
                    view()
                        .flex_1()
                        .items_center()
                        .justify_center()
                        .gap_1()
                        .child(
                            nsh_image(src)
                                .max_w(px(if loc == ImagePreviewLocation::Side {
                                    w - 24.0
                                } else {
                                    520.0
                                }))
                                .max_h(px(if loc == ImagePreviewLocation::Side {
                                    320.0
                                } else {
                                    h - 36.0
                                })),
                        )
                        .child(
                            text(format!("{iw}×{ih} · {path_or_label}"))
                                .text_size(px(11.0))
                                .text_color(move || t.text_secondary()),
                        )
                },
            ))
            .child(when(
                move || preview_src.with(Option::is_none),
                move || {
                    text("No image preview")
                        .text_size(px(12.0))
                        .text_color(move || t.text_secondary())
                },
            ));
        if loc == ImagePreviewLocation::Side {
            box_view.w(px(w))
        } else {
            box_view.h(px(h))
        }
    };

    let side = move || store.image_preview_location.get() == ImagePreviewLocation::Side;
    view()
        .flex_1()
        .gap_3()
        .child(when(
            side,
            move || {
                view()
                    .flex_1()
                    .flex_row()
                    .gap_3()
                    .child(list_card())
                    .child(when(show_preview, preview_panel))
            },
        ))
        .child(when(
            move || !side(),
            move || {
                view()
                    .flex_1()
                    .flex_col()
                    .gap_3()
                    .child(list_card())
                    .child(when(show_preview, preview_panel))
            },
        ))
}

fn list_header(store: AppStore) -> View {
    let t = store.theme;
    let widths = move || ColumnLayout::load(&store.task_list_column_widths.get());
    let titles = [
        m::TaskListView_Filename,
        m::TaskListView_Status,
        m::TaskListView_Progress,
        m::TaskListView_Speed,
        m::TaskListView_Elapsed,
        m::TaskListView_Remaining,
    ];
    let mut row = view()
        .h(px(28.0))
        .flex_row()
        .items_center()
        .bg(move || t.bg_toolbar())
        .border_b_1()
        .border_color(move || t.separator())
        .child(view().w(px(STATUS_ICON_WIDTH)));
    for (col, key) in titles.into_iter().enumerate() {
        row = row.child(
            view()
                .w(move || px(widths().width(col)))
                .px_1()
                .child(
                    text(tr(key))
                        .text_size(px(12.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || t.text_secondary()),
                ),
        );
    }
    row.child(
        view().flex_1().px_1().child(
            text(tr(m::TaskListView_URL))
                .text_size(px(12.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(move || t.text_secondary()),
        ),
    )
}

fn task_row_view(
    store: AppStore,
    entry: Memo<Option<CaptureEntry>>,
    filtered: Memo<Vec<CaptureEntry>>,
) -> impl IntoElement {
    let t = store.theme;
    let widths = move || ColumnLayout::load(&store.task_list_column_widths.get());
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
                let items = nodes_to_menu_items(store, nodes, sel);
                let _ = popup_menu_at(items, e.page_position);
            }
        })
        .child(
            view()
                .w(px(STATUS_ICON_WIDTH))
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
                .child(sharex_nsh_ui::icon(
                    cells
                        .get()
                        .map(|(_, c)| c.status_icon)
                        .unwrap_or(i::CIRCLE_CHECK),
                    13.0,
                )),
        )
        .child(list_cell(
            t,
            move || cells.get().map(|(e, _)| entry_title(&e)).unwrap_or_default(),
            Some(move || widths().width(0)),
            selected,
            true,
        ))
        .child(list_cell(
            t,
            move || cells.get().map(|(_, c)| c.status).unwrap_or_default(),
            Some(move || widths().width(1)),
            selected,
            false,
        ))
        .child(list_cell(
            t,
            move || cells.get().map(|(_, c)| c.progress).unwrap_or_default(),
            Some(move || widths().width(2)),
            selected,
            false,
        ))
        .child(list_cell(
            t,
            move || cells.get().map(|(_, c)| c.speed).unwrap_or_default(),
            Some(move || widths().width(3)),
            selected,
            false,
        ))
        .child(list_cell(
            t,
            move || cells.get().map(|(_, c)| c.elapsed).unwrap_or_default(),
            Some(move || widths().width(4)),
            selected,
            false,
        ))
        .child(list_cell(
            t,
            move || cells.get().map(|(_, c)| c.remaining).unwrap_or_default(),
            Some(move || widths().width(5)),
            selected,
            false,
        ))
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
    let base = view().px_1().child(
        text(value)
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
        Some(w) => base.w(move || px(w())),
        None => base.flex_1(),
    }
}

fn thumbnail_grid(store: AppStore, filtered: Memo<Vec<CaptureEntry>>) -> impl IntoElement {
    let t = store.theme;
    scroll().flex_1().child(
        view()
            .flex_row()
            .flex_wrap()
            .gap_3()
            .child(each(
                filtered,
                |entry| entry.id,
                move |item, _| thumbnail_card(store, item, filtered, t),
            )),
    )
}

fn thumbnail_card(
    store: AppStore,
    item: ReadSignal<CaptureEntry>,
    filtered: Memo<Vec<CaptureEntry>>,
    t: ShareXTheme,
) -> impl IntoElement {
    let sz = store.thumbnail_size.get_untracked();
    let card_w = (sz.width.max(96) as f32).min(300.0);
    let card_h = (sz.height.max(72) as f32).min(240.0);
    let id = item.with_untracked(|e| e.id);
    let selected = move || store.is_task_selected(id);
    let title_top = move || store.thumbnail_title_location.get() == ThumbnailTitleLocation::Top;

    let thumb_src = computed(move || {
        let e = item.get();
        if let Some((src, _, _)) = e.image_preview {
            return Some(src);
        }
        if let Some(ref p) = e.path {
            let path = Path::new(p);
            if is_image_file(path) && path.is_file() {
                if let Ok(img) = crate::capture_service::load_rgba_image(path) {
                    let resized = image::imageops::thumbnail(&img, card_w as u32, card_h as u32);
                    return Some(ImageSrc::rgba(
                        resized.width(),
                        resized.height(),
                        resized.into_raw(),
                    ));
                }
            }
        }
        None
    });

    let title_bar = move || {
        view()
            .w_full()
            .px_1()
            .child(
                text(move || entry_title(&item.get()))
                    .text_size(px(12.0))
                    .text_color(move || if selected() { t.accent_fg() } else { t.text() }),
            )
    };

    let image_box = view()
        .w(px(card_w))
        .h(px(card_h))
        .rounded(px(4.0))
        .bg(move || t.bg_main())
        .items_center()
        .justify_center()
        .relative()
        .child(when(
            move || thumb_src.with(Option::is_some),
            move || {
                let src = thumb_src.get().unwrap();
                nsh_image(src).max_w(px(card_w)).max_h(px(card_h))
            },
        ))
        .child(when(
            move || thumb_src.with(Option::is_none),
            move || {
                view()
                    .text_color(move || t.text_secondary())
                    .child(sharex_nsh_ui::icon(placeholder_icon(&item.get()), 36.0))
            },
        ))
        .child(when(
            move || {
                let e = item.get();
                is_working_status(e.task_status) && e.progress.is_some()
            },
            move || {
                let pct = item
                    .get()
                    .progress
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
        .p_2()
        .gap_1()
        .rounded(px(6.0))
        .border_1()
        .bg(move || {
            if selected() {
                t.accent()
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
                let entry = item.get();
                run_thumbnail_click(store, entry);
            }
        })
        .on_context_menu(move |e: &ContextMenuEvent| {
            store.right_select_task(id);
            let sel = store.selected_entries();
            let nodes = build_nodes_for_store(store, &sel);
            let items = nodes_to_menu_items(store, nodes, sel);
            let _ = popup_menu_at(items, e.page_position);
        })
        .child(when(title_top, title_bar))
        .child(image_box)
        .child(when(move || !title_top(), title_bar))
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

/// File delete confirmation dialog (`ConfirmFileDelete` with "Don't remind me again").
pub fn delete_confirm_dialog(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    app_window()
        .id("delete-file-confirm")
        .kind(WindowKind::Dialog)
        .parent("main")
        .default_size(size(px(440.0), px(190.0)))
        .title(move || { let _ = store.theme.language.get(); format!(
            "ShareX - {}",
            tr(m::MainForm_tsmiDeleteSelectedFile_Click_File_delete_confirmation)
        ) })
        .open(move || store.delete_confirm_open.get())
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
                                    let ids = store.delete_confirm_ids.get_untracked();
                                    execute_delete_files(store, &ids);
                                }
                            },
                        )),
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
}
