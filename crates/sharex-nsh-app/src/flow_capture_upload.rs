//! Capture and upload flow windows (#2009):
//! - After capture window (`after_capture_window.rs`)
//! - Before upload window (`before_upload_window.rs`)
//! - After upload window (`after_upload_window.rs`)
//! - File exists prompt (`file_exist_window.rs`)
//! - Shared `FlowHub` state backing all Slice 2 real NSH windows.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use image::RgbaImage;
use nsh_base::{button, input};
use nsh_core::{
    desktop::{WindowAttributes, WindowLevel, WindowPosition},
    element::{
        AnyElement, ImageSrc,
        desktop::{MenuItem, popup_menu, popup_menu_at, window as app_window},
        image as nsh_image, scroll,
    },
    geometry::{px, size},
    prelude::*,
};
use sharex_core::{
    AfterCaptureTasks, AfterUploadTasks,
    destinations::{FILE_DESTINATIONS, IMAGE_DESTINATIONS, TEXT_DESTINATIONS, URL_SHORTENERS},
    files::{IMAGE_EXTENSIONS, file_name as path_file_name, file_name_extension, file_stem},
    name_parser::{NameParser, NameParserType},
    settings::{ClipboardFormat, TaskRouteOverride, TaskSettings},
    task_helpers,
    text::{after_capture_task_description, after_upload_task_description},
};
use sharex_icons::app as i;
use sharex_l10n::{main as m, tr, uploaders as u};
use sharex_nsh_ui::{
    ActionVariant, Rgba8Ext, ShareXTheme, card, check_item, icon, section_heading,
};
use sharex_uploaders::{
    DataKind, Destinations, FileTypeRef, PremadeFileType, UploadersConfig,
    routes::{FileTypeRouteTable, RouteOutcome, resolve_upload_route_for_task},
};

use crate::{
    main_task_menu::{pattern, upload_info},
    store::{AppStore, CaptureEntry, CaptureTarget},
    store_settings::{LocalSlot, headless, load_app_config, load_uploaders},
};

/// Shared reactive state container for all Slice 2 real NSH flow windows.
#[derive(Clone, Copy)]
pub struct FlowHub {
    pub after_capture_open: Signal<bool>,
    pub after_capture_rev: Signal<u64>,
    pub after_capture_slot: LocalSlot<Option<AfterCaptureSession>>,

    pub before_upload_open: Signal<bool>,
    pub before_upload_rev: Signal<u64>,
    pub before_upload_slot: LocalSlot<Option<BeforeUploadSession>>,

    pub after_upload_open: Signal<bool>,
    pub after_upload_rev: Signal<u64>,
    pub after_upload_slot: LocalSlot<Option<AfterUploadSession>>,

    pub file_exist_open: Signal<bool>,
    pub file_exist_rev: Signal<u64>,
    pub file_exist_slot: LocalSlot<Option<FileExistSession>>,

    pub confirm_open: Signal<bool>,
    pub confirm_rev: Signal<u64>,
    pub confirm_slot: LocalSlot<Option<crate::flow_upload_dialogs::UploadConfirmSession>>,

    pub dialog_open: Signal<bool>,
    pub dialog_rev: Signal<u64>,
    pub dialog_input: Signal<String>,
    pub dialog_slot: LocalSlot<Option<crate::flow_upload_dialogs::UploadDialogSession>>,

    pub prompt_open: Signal<bool>,
    pub prompt_rev: Signal<u64>,
    pub prompt_slot: LocalSlot<Option<crate::flow_upload_dialogs::PromptSession>>,
    pub prompt_tx: LocalSlot<Option<Arc<std::sync::mpsc::SyncSender<crate::flow_upload_dialogs::PromptRequest>>>>,

    pub drag_drop_open: Signal<bool>,
    pub drag_drop_task: LocalSlot<Option<TaskSettings>>,
    pub drag_drop_hover: Signal<bool>,
    pub drag_drop_over: Signal<bool>,

    pub response_open: Signal<bool>,
    pub response_rev: Signal<u64>,
    pub response_slot: LocalSlot<Option<crate::flow_diagnostics::ResponseSession>>,

    pub error_open: Signal<bool>,
    pub error_rev: Signal<u64>,
    pub error_slot: LocalSlot<Option<crate::flow_diagnostics::ErrorSession>>,

    pub toast_open: Signal<bool>,
    pub toast_rev: Signal<u64>,
    pub toast_slot: LocalSlot<Option<crate::notification::ToastSession>>,
    pub toast_hovered: Signal<bool>,
    pub toast_gen: Signal<u64>,
}

impl FlowHub {
    pub fn new() -> Self {
        Self {
            after_capture_open: signal(false),
            after_capture_rev: signal(0),
            after_capture_slot: LocalSlot::new(None),
            before_upload_open: signal(false),
            before_upload_rev: signal(0),
            before_upload_slot: LocalSlot::new(None),
            after_upload_open: signal(false),
            after_upload_rev: signal(0),
            after_upload_slot: LocalSlot::new(None),
            file_exist_open: signal(false),
            file_exist_rev: signal(0),
            file_exist_slot: LocalSlot::new(None),
            confirm_open: signal(false),
            confirm_rev: signal(0),
            confirm_slot: LocalSlot::new(None),
            dialog_open: signal(false),
            dialog_rev: signal(0),
            dialog_input: signal(String::new()),
            dialog_slot: LocalSlot::new(None),
            prompt_open: signal(false),
            prompt_rev: signal(0),
            prompt_slot: LocalSlot::new(None),
            prompt_tx: LocalSlot::new(None),
            drag_drop_open: signal(false),
            drag_drop_task: LocalSlot::new(None),
            drag_drop_hover: signal(false),
            drag_drop_over: signal(false),
            response_open: signal(false),
            response_rev: signal(0),
            response_slot: LocalSlot::new(None),
            error_open: signal(false),
            error_rev: signal(0),
            error_slot: LocalSlot::new(None),
            toast_open: signal(false),
            toast_rev: signal(0),
            toast_slot: LocalSlot::new(None),
            toast_hovered: signal(false),
            toast_gen: signal(0),
        }
    }

    pub fn close_toast(&self) {
        self.toast_gen.update(|g| *g += 1);
        self.toast_open.set(false);
        self.toast_slot.set(None);
    }
}

pub fn accent_text_color(t: ShareXTheme) -> Hsla {
    t.palette().accent_text.to_hsla()
}

pub fn danger_color(t: ShareXTheme) -> Hsla {
    t.palette().status_error.to_hsla()
}

pub fn radio_dot(t: ShareXTheme, active: impl Fn() -> bool + Copy + 'static) -> AnyElement {
    view()
        .size(px(16.0))
        .rounded(px(8.0))
        .border_1()
        .border_color(move || {
            if active() {
                t.accent_fg()
            } else {
                t.control_border()
            }
        })
        .items_center()
        .justify_center()
        .child(when(
            active,
            move || view().size(px(8.0)).rounded(px(4.0)).bg(move || t.accent_fg()),
        ))
        .into_element()
}

/// Flow dialog action button with reactive `enabled` state.
pub fn flow_action_button(
    t: ShareXTheme,
    label: impl IntoReactive<SharedString> + 'static,
    variant: ActionVariant,
    enabled: bool,
    on_press: impl Fn() + 'static,
) -> AnyElement {
    button()
        .disabled(move || !enabled)
        .on_press(on_press)
        .flex_row()
        .items_center()
        .justify_center()
        .gap_2()
        .h(px(32.0))
        .px_3()
        .rounded(px(4.0))
        .bg(move || match variant {
            ActionVariant::Primary => t.accent(),
            ActionVariant::Secondary => t.control_bg(),
            ActionVariant::Ghost => Hsla::transparent_black(),
        })
        .border_1()
        .border_color(move || match variant {
            ActionVariant::Primary => t.accent_border(),
            ActionVariant::Secondary => t.control_border(),
            ActionVariant::Ghost => Hsla::transparent_black(),
        })
        .active(|s| s.opacity(0.78))
        .disabled_style(|s| s.opacity(0.45))
        .child(text(label).text_size(px(13.0)).text_color(move || match variant {
            ActionVariant::Primary => t.accent_fg(),
            _ => t.text(),
        }))
        .into_element()
}

/// Shared toolbar-toned header bar for ShareX flow dialogs.
pub fn flow_header(
    t: ShareXTheme,
    icon_key: &'static str,
    title: impl IntoReactive<SharedString> + 'static,
    subtitle: Option<SharedString>,
    accent_color: Option<bool>,
) -> impl IntoElement {
    view()
        .w_full()
        .px(px(18.0))
        .py(px(12.0))
        .bg(move || t.bg_toolbar())
        .border_b_1()
        .border_color(move || t.border())
        .flex_row()
        .items_center()
        .gap_3()
        .child(
            view()
                .size(px(38.0))
                .rounded(px(8.0))
                .bg(move || {
                    if accent_color == Some(false) {
                        danger_color(t)
                    } else {
                        t.accent()
                    }
                })
                .items_center()
                .justify_center()
                .child(
                    view()
                        .text_color(move || t.accent_fg())
                        .child(icon(icon_key, 20.0)),
                ),
        )
        .child({
            let has_sub = subtitle.is_some();
            let sub_text = subtitle.unwrap_or_default();
            view()
                .flex_1()
                .min_w(px(0.0))
                .gap(px(2.0))
                .child(
                    text(title)
                        .text_size(px(18.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || {
                            if accent_color == Some(false) {
                                danger_color(t)
                            } else {
                                accent_text_color(t)
                            }
                        }),
                )
                .child(when(
                    move || has_sub,
                    move || {
                        text(sub_text.clone())
                            .text_size(px(13.0))
                            .text_color(move || t.text_secondary())
                    },
                ))
        })
}

/// Copies an in-memory RGBA image or image file to the system clipboard when not headless.
pub fn copy_preview_to_clipboard(img: Option<&RgbaImage>, path: Option<&Path>, store: AppStore) {
    if headless() {
        store
            .status_line
            .set("Copied preview image to clipboard.".to_owned());
        return;
    }
    let copied = if let Some(rgba) = img {
        sharex_core::clipboard::copy_image(rgba)
    } else if let Some(p) = path {
        sharex_core::clipboard::copy_image_from_file(p)
    } else {
        Ok(())
    };
    match copied {
        Ok(()) => store
            .status_line
            .set("Copied preview image to clipboard.".to_owned()),
        Err(err) => store
            .status_line
            .set(format!("Copy preview image failed: {err}")),
    }
}

/// Image preview card with optional right-click Copy preview image menu and dimensions badge.
pub fn preview_panel(
    t: ShareXTheme,
    preview: Option<(ImageSrc, u32, u32)>,
    rgba: Option<Arc<RgbaImage>>,
    file_path: Option<PathBuf>,
    empty_label: &'static str,
    copy_label: &'static str,
    store: AppStore,
) -> impl IntoElement {
    let preview_dims = preview.as_ref().map(|(_, w, h)| format!("{w} × {h}"));
    card(t)
        .flex_1()
        .min_h(px(180.0))
        .p(px(10.0))
        .items_center()
        .justify_center()
        .on_context_menu({
            let rgba = rgba.clone();
            let file_path = file_path.clone();
            move |e: &ContextMenuEvent| {
                if rgba.is_none() && file_path.is_none() {
                    return;
                }
                let rgba_inner = rgba.clone();
                let path_inner = file_path.clone();
                let items = vec![MenuItem::new(copy_label).on_select(move || {
                    copy_preview_to_clipboard(rgba_inner.as_deref(), path_inner.as_deref(), store);
                })];
                let _ = popup_menu_at(items, e.page_position);
            }
        })
        .child(if let Some((src, _, _)) = preview {
            let has_dims = preview_dims.is_some();
            let dims_text = preview_dims.unwrap_or_default();
            view()
                .flex_1()
                .w_full()
                .items_center()
                .justify_center()
                .gap_2()
                .child(
                    nsh_image(src)
                        .max_w(px(480.0))
                        .max_h(px(340.0))
                        .rounded(px(6.0)),
                )
                .child(when(
                    move || has_dims,
                    move || {
                        view()
                            .px(px(8.0))
                            .py(px(3.0))
                            .rounded(px(4.0))
                            .bg(move || t.control_bg())
                            .child(
                                text(dims_text.clone())
                                    .text_size(px(11.0))
                                    .text_color(move || t.text_secondary()),
                            )
                    },
                ))
        } else {
            view()
                .flex_1()
                .w_full()
                .items_center()
                .justify_center()
                .child(
                    text(empty_label)
                        .text_size(px(13.0))
                        .text_color(move || t.text_secondary()),
                )
        })
}

// =============================================================================
// 1. After capture window
// =============================================================================

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Goal {
    None,
    CopyImage,
    CopyFilePath,
    CopyUrl,
}

impl Goal {
    pub fn text(self) -> (&'static str, &'static str) {
        match self {
            Self::CopyImage => (
                tr(m::AfterCaptureWindow_GoalCopyImage),
                tr(m::AfterCaptureWindow_GoalCopyImageDescription),
            ),
            Self::CopyFilePath => (
                tr(m::AfterCaptureWindow_GoalCopyFilePath),
                tr(m::AfterCaptureWindow_GoalCopyFilePathDescription),
            ),
            Self::CopyUrl => (
                tr(m::AfterCaptureWindow_GoalCopyUrl),
                tr(m::AfterCaptureWindow_GoalCopyUrlDescription),
            ),
            Self::None => ("", ""),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Capture(AfterCaptureTasks),
    Upload(AfterUploadTasks),
}

impl Step {
    pub fn description(self) -> &'static str {
        match self {
            Self::Capture(t) => after_capture_task_description(t),
            Self::Upload(t) => after_upload_task_description(t),
        }
    }
}

const GOAL_CAPTURE_TASKS: [AfterCaptureTasks; 5] = [
    AfterCaptureTasks::CopyImageToClipboard,
    AfterCaptureTasks::CopyFileToClipboard,
    AfterCaptureTasks::CopyFilePathToClipboard,
    AfterCaptureTasks::CopyFolderPathToClipboard,
    AfterCaptureTasks::UploadImageToHost,
];

fn is_goal_task(task: AfterCaptureTasks) -> bool {
    GOAL_CAPTURE_TASKS.contains(&task)
}

pub fn available_goals(has_image: bool, can_upload: bool) -> Vec<Goal> {
    let mut goals = Vec::new();
    if has_image {
        goals.push(Goal::CopyImage);
    }
    goals.push(Goal::CopyFilePath);
    if can_upload {
        goals.push(Goal::CopyUrl);
    }
    goals
}

pub fn infer_goal(capture: AfterCaptureTasks, available: &[Goal]) -> Goal {
    let goal = if capture.contains(AfterCaptureTasks::UploadImageToHost) {
        Goal::CopyUrl
    } else if capture.contains(AfterCaptureTasks::CopyFilePathToClipboard) {
        Goal::CopyFilePath
    } else if capture.contains(AfterCaptureTasks::CopyImageToClipboard) {
        Goal::CopyImage
    } else {
        Goal::None
    };
    if available.contains(&goal) {
        goal
    } else {
        Goal::None
    }
}

pub fn required_tasks(goal: Goal, file_already_saved: bool) -> Vec<Step> {
    let mut tasks = Vec::new();
    if goal == Goal::CopyFilePath && !file_already_saved {
        tasks.push(Step::Capture(AfterCaptureTasks::SaveImageToFile));
    }
    match goal {
        Goal::CopyImage => tasks.push(Step::Capture(AfterCaptureTasks::CopyImageToClipboard)),
        Goal::CopyFilePath => {
            tasks.push(Step::Capture(AfterCaptureTasks::CopyFilePathToClipboard))
        }
        Goal::CopyUrl => {
            tasks.push(Step::Capture(AfterCaptureTasks::UploadImageToHost));
            tasks.push(Step::Upload(AfterUploadTasks::CopyURLToClipboard));
        }
        Goal::None => {}
    }
    tasks
}

pub fn is_extra_available(task: AfterCaptureTasks, goal: Goal, file_already_saved: bool) -> bool {
    if is_goal_task(task) {
        return false;
    }
    let image_only = [
        AfterCaptureTasks::SaveImageToFile,
        AfterCaptureTasks::SaveImageToFileWithDialog,
        AfterCaptureTasks::SaveThumbnailImageToFile,
        AfterCaptureTasks::BeautifyImage,
        AfterCaptureTasks::AddImageEffects,
        AfterCaptureTasks::AnnotateImage,
        AfterCaptureTasks::OpenInPhotoEditor,
        AfterCaptureTasks::PinToScreen,
        AfterCaptureTasks::SendImageToPrinter,
    ];
    if file_already_saved && image_only.contains(&task) {
        return false;
    }
    if task == AfterCaptureTasks::SaveImageToFile || task == AfterCaptureTasks::DeleteFile {
        return goal != Goal::CopyFilePath;
    }
    if task == AfterCaptureTasks::ShowBeforeUploadWindow {
        return goal == Goal::CopyUrl;
    }
    true
}

pub fn resolve_after_capture(
    goal: Goal,
    capture_extras: AfterCaptureTasks,
    upload_extras: AfterUploadTasks,
    file_already_saved: bool,
) -> (AfterCaptureTasks, AfterUploadTasks) {
    let mut capture = AfterCaptureTasks::None;
    for (task, _) in AfterCaptureTasks::ALL {
        if capture_extras.contains(*task) && is_extra_available(*task, goal, file_already_saved) {
            capture = capture | *task;
        }
    }
    let mut upload = upload_extras;
    for step in required_tasks(goal, file_already_saved) {
        match step {
            Step::Capture(t) => capture = capture | t,
            Step::Upload(t) => upload = upload | t,
        }
    }
    (capture, upload)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AfterCaptureDestinationOption {
    pub label: String,
    pub image: String,
    pub file: Option<String>,
    /// A "My destinations" instance id; the built-in host fields are unused then.
    pub instance: Option<String>,
}

impl AfterCaptureDestinationOption {
    pub fn select(&self, task: &mut TaskSettings) {
        if let Some(id) = &self.instance {
            // Destination routes outrank `image_destination`, so an instance has to be a task route
            // override. "Other files" alone catches every file type, including custom ones.
            task.route_overrides = vec![TaskRouteOverride {
                file_type: FileTypeRef::Premade(PremadeFileType::OtherFiles).to_key(),
                instance_id: Some(id.clone()),
            }];
            return;
        }
        task.image_destination = self.image.clone();
        if let Some(file) = &self.file {
            task.image_file_destination = file.clone();
        }
    }

    fn is_selected(&self, task: &TaskSettings) -> bool {
        match &self.file {
            None => task.image_destination == self.image,
            Some(file) => {
                task.image_destination == "FileUploader" && &task.image_file_destination == file
            }
        }
    }
}

fn destination_valid(name: &str, config: &UploadersConfig) -> bool {
    let valid_index =
        |i: i32| usize::try_from(i).is_ok_and(|idx| idx < config.custom_uploaders_list.len());
    match name {
        "CustomImageUploader" => valid_index(config.custom_image_uploader_selected),
        "CustomFileUploader" => valid_index(config.custom_file_uploader_selected),
        _ => sharex_uploaders::instance_validate::validate_uploader_config(name, config).is_ok(),
    }
}

fn after_capture_custom_label(
    index: i32,
    task: &TaskSettings,
    config: &UploadersConfig,
    fallback: &str,
) -> String {
    let count = config.custom_uploaders_list.len() as i32;
    let resolved = if task.override_custom_uploader {
        let i = task.custom_uploader_index;
        if (0..count).contains(&i) { i } else { 0 }
    } else {
        index
    };
    match usize::try_from(resolved)
        .ok()
        .and_then(|idx| config.custom_uploaders_list.get(idx))
    {
        Some(item) => tr(m::AfterCaptureWindow_CustomUploader).replace("{0}", &item.display_name()),
        None => fallback.to_owned(),
    }
}

/// The image destinations from "My destinations", preselecting the one the routes would use.
fn after_capture_instance_options(
    task: &TaskSettings,
    config: &UploadersConfig,
    routes: &FileTypeRouteTable,
) -> (Vec<AfterCaptureDestinationOption>, Option<usize>) {
    let instances =
        routes.compatible_instances_for(&FileTypeRef::Premade(PremadeFileType::Images));
    if instances.is_empty() {
        return (Vec::new(), None);
    }
    let defaults = Destinations {
        image: task.image_destination.clone(),
        image_file: task.image_file_destination.clone(),
        text: task.text_destination.clone(),
        text_file: task.text_file_destination.clone(),
        file: task.file_destination.clone(),
        url_shortener: task.url_shortener_destination.clone(),
    };
    let routed = match resolve_upload_route_for_task(
        config,
        &defaults,
        routes,
        &task.route_overrides,
        &[],
        None,
        DataKind::Image,
        "capture.png",
    ) {
        RouteOutcome::Resolved(resolution) => resolution.instance_id,
        RouteOutcome::BrokenRoute { .. } => None,
    };
    let selected = instances.iter().position(|i| routed.as_deref() == Some(i.id.as_str()));
    let options = instances
        .into_iter()
        .map(|instance| AfterCaptureDestinationOption {
            label: instance.name.clone(),
            image: String::new(),
            file: None,
            instance: Some(instance.id.clone()),
        })
        .collect();
    (options, selected)
}

/// Lists "My destinations"; the built-in hosts only when none is set up for images.
pub fn after_capture_destination_options(
    task: &TaskSettings,
    config: &UploadersConfig,
    routes: &FileTypeRouteTable,
) -> (Vec<AfterCaptureDestinationOption>, Option<usize>) {
    let (mine, selected) = after_capture_instance_options(task, config, routes);
    if !mine.is_empty() {
        return (mine, selected);
    }
    let mut options = Vec::new();
    for name in IMAGE_DESTINATIONS.names() {
        if name == "FileUploader" || !destination_valid(name, config) {
            continue;
        }
        let mut label = IMAGE_DESTINATIONS.describe(name).to_owned();
        if name == "CustomImageUploader" {
            label =
                after_capture_custom_label(config.custom_image_uploader_selected, task, config, &label);
        }
        options.push(AfterCaptureDestinationOption {
            label,
            image: name.to_owned(),
            file: None,
            instance: None,
        });
    }
    for name in FILE_DESTINATIONS.names() {
        if !destination_valid(name, config) {
            continue;
        }
        let mut label = FILE_DESTINATIONS.describe(name).to_owned();
        if name == "CustomFileUploader" {
            label =
                after_capture_custom_label(config.custom_file_uploader_selected, task, config, &label);
        }
        options.push(AfterCaptureDestinationOption {
            label,
            image: "FileUploader".to_owned(),
            file: Some(name.to_owned()),
            instance: None,
        });
    }
    let selected = options.iter().position(|o| o.is_selected(task));
    (options, selected)
}

#[derive(Clone)]
pub struct AfterCaptureSession {
    pub image: Option<Arc<RgbaImage>>,
    pub preview: Option<(ImageSrc, u32, u32)>,
    pub prefix: String,
    pub saved_path: Option<PathBuf>,
    pub file_already_saved: bool,
    pub task: TaskSettings,
    pub goal: Goal,
    pub capture_extras: AfterCaptureTasks,
    pub upload_extras: AfterUploadTasks,
    pub destinations: Vec<AfterCaptureDestinationOption>,
    pub selected_dest: Option<usize>,
    pub initial_dest: Option<usize>,
    pub file_name: String,
}

impl AfterCaptureSession {
    pub fn from_image(
        img: RgbaImage,
        prefix: String,
        task: TaskSettings,
        can_upload: bool,
        routes: &FileTypeRouteTable,
    ) -> Self {
        let w = img.width();
        let h = img.height();
        let preview = Some((ImageSrc::rgba(w, h, img.as_raw().clone()), w, h));
        let image = Some(Arc::new(img));
        let goals = available_goals(true, can_upload);
        let goal = infer_goal(task.after_capture_job, &goals);
        let upload_cfg = load_uploaders();
        let (destinations, selected_dest) = after_capture_destination_options(&task, &upload_cfg, routes);
        let mut parser = NameParser::new(NameParserType::FileName);
        let parsed = parser.parse(&task.upload().name_format_pattern);
        let file_name = if parsed.trim().is_empty() {
            format!("ShareX_{prefix}_{}", chrono::Local::now().format("%Y-%m-%d_%H-%M-%S"))
        } else {
            parsed
        };
        Self {
            image,
            preview,
            prefix,
            saved_path: None,
            file_already_saved: false,
            capture_extras: task.after_capture_job,
            upload_extras: task.after_upload_job,
            goal,
            destinations,
            selected_dest,
            initial_dest: selected_dest,
            file_name,
            task,
        }
    }
}

pub fn open_after_capture_window(store: AppStore, img: RgbaImage, prefix: &str, task: TaskSettings) {
    let can_upload = !store.disable_upload.get_untracked();
    let routes = store.routes_snapshot();
    let session =
        AfterCaptureSession::from_image(img, prefix.to_owned(), task, can_upload, &routes);
    store.flow.after_capture_slot.set(Some(session));
    store.flow.after_capture_rev.update(|n| *n += 1);
    store.flow.after_capture_open.set(true);
    store
        .status_line
        .set("After capture window open.".to_owned());
}

fn finish_after_capture_continue(store: AppStore, mut session: AfterCaptureSession) {
    let (capture, upload) = resolve_after_capture(
        session.goal,
        session.capture_extras,
        session.upload_extras,
        session.file_already_saved,
    );
    if let Some(idx) = session.selected_dest
        && let Some(opt) = session.destinations.get(idx)
        // An untouched instance keeps the normal routing, which also covers non-image files.
        && (opt.instance.is_none() || session.selected_dest != session.initial_dest)
    {
        opt.select(&mut session.task);
    }
    session.task.after_capture_job = capture;
    session.task.after_upload_job = upload;
    let chosen_name = session.file_name.trim().to_owned();
    store.flow.after_capture_open.set(false);
    store.flow.after_capture_slot.set(None);

    if let Some(rgba) = session.image {
        store.finish_captured_image_with_task(
            (*rgba).clone(),
            &session.prefix,
            session.task,
            true,
            (!chosen_name.is_empty()).then_some(chosen_name),
        );
    } else if let Some(path) = session.saved_path {
        store.upload_file_path(path, session.task);
    }
}

fn finish_after_capture_copy_only(store: AppStore, mut session: AfterCaptureSession) {
    if session.file_already_saved {
        return;
    }
    session.task.after_capture_job = AfterCaptureTasks::CopyImageToClipboard;
    session.task.after_upload_job = AfterUploadTasks::None;
    let chosen_name = session.file_name.trim().to_owned();
    store.flow.after_capture_open.set(false);
    store.flow.after_capture_slot.set(None);
    if let Some(rgba) = session.image {
        store.finish_captured_image_with_task(
            (*rgba).clone(),
            &session.prefix,
            session.task,
            false,
            (!chosen_name.is_empty()).then_some(chosen_name),
        );
    }
}

pub fn after_capture_window(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let flow = store.flow;
    let mut attrs = WindowAttributes::default();
    attrs.level = Some(WindowLevel::Floating);
    attrs.min_size = Some(Some(size(px(820.0), px(540.0))));
    app_window()
        .id("after-capture")
        .title(move || { let _ = store.theme.language.get(); tr(m::AfterCaptureWindow_Title) })
        .default_size(size(px(1080.0), px(700.0)))
        .default_position(WindowPosition::Center)
        .attributes(attrs)
        .open(move || flow.after_capture_open.get())
        .on_close_press(move |_| {
            flow.after_capture_open.set(false);
            flow.after_capture_slot.set(None);
        })
        .content(move || {
            let Some(session) = flow.after_capture_slot.get_untracked() else {
                return view().flex_1();
            };
            let has_image = session.image.is_some();
            let file_already_saved = session.file_already_saved;
            let capture_list: Vec<AfterCaptureTasks> = AfterCaptureTasks::ALL
                .iter()
                .map(|(t, _)| *t)
                .filter(|task| {
                    *task != AfterCaptureTasks::ShowQuickTaskMenu
                        && *task != AfterCaptureTasks::ShowAfterCaptureWindow
                        && !is_goal_task(*task)
                })
                .collect();
            let upload_list: Vec<AfterUploadTasks> = AfterUploadTasks::ALL
                .iter()
                .map(|(t, _)| *t)
                .filter(|task| *task != AfterUploadTasks::CopyURLToClipboard)
                .collect();

            let goal_cards = dynamic(move || {
                let can_upload = !store.disable_upload.get();
                let goals = available_goals(has_image, can_upload);
                let mut cards = view().gap(px(6.0));
                for g in goals {
                    let (title, desc) = g.text();
                    let is_active = move || {
                        let _ = flow.after_capture_rev.get();
                        flow.after_capture_slot
                            .with_untracked(|slot| slot.as_ref().is_some_and(|s| s.goal == g))
                    };
                    cards = cards.child(
                        button()
                            .on_press(move || {
                                flow.after_capture_slot.update(|slot| {
                                    if let Some(s) = slot {
                                        s.goal = g;
                                    }
                                });
                                flow.after_capture_rev.update(|n| *n += 1);
                            })
                            .w_full()
                            .px(px(10.0))
                            .py(px(7.0))
                            .rounded(px(6.0))
                            .bg(move || if is_active() { t.accent() } else { t.control_bg() })
                            .border_1()
                            .border_color(move || {
                                if is_active() {
                                    t.accent_border()
                                } else {
                                    t.control_border()
                                }
                            })
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .child(radio_dot(t, is_active))
                            .child(
                                view()
                                    .flex_1()
                                    .gap(px(1.0))
                                    .child(
                                        text(title)
                                            .text_size(px(13.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(move || {
                                                if is_active() { t.accent_fg() } else { t.text() }
                                            }),
                                    )
                                    .child(text(desc).text_size(px(11.0)).text_color(move || {
                                        if is_active() {
                                            t.accent_fg()
                                        } else {
                                            t.text_secondary()
                                        }
                                    })),
                            ),
                    );
                }
                cards
            });

            let required_card = dynamic(move || {
                let _ = flow.after_capture_rev.get();
                let steps = flow.after_capture_slot.with_untracked(|slot| {
                    slot.as_ref()
                        .map(|s| required_tasks(s.goal, s.file_already_saved))
                        .unwrap_or_default()
                });
                if steps.is_empty() {
                    return None;
                }
                let mut required_col = view().gap(px(3.0));
                for step in &steps {
                    required_col = required_col.child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                view()
                                    .text_color(move || accent_text_color(t))
                                    .child(icon(i::CHECK, 12.0)),
                            )
                            .child(
                                text(step.description())
                                    .text_size(px(12.0))
                                    .text_color(move || t.text()),
                            ),
                    );
                }
                Some(
                    card(t)
                        .gap(px(6.0))
                        .child(section_heading(
                            t,
                            tr(m::AfterCaptureWindow_RequiredHeading),
                        ))
                        .child(required_col),
                )
            });

            let mut also_col = view().gap(px(2.0));
            for task_flag in capture_list {
                let enabled = move || {
                    let _ = flow.after_capture_rev.get();
                    flow.after_capture_slot.with_untracked(|slot| {
                        slot.as_ref().is_some_and(|s| {
                            is_extra_available(task_flag, s.goal, s.file_already_saved)
                        })
                    })
                };
                let checked = move || {
                    let _ = flow.after_capture_rev.get();
                    flow.after_capture_slot.with_untracked(|slot| {
                        slot.as_ref()
                            .is_some_and(|s| s.capture_extras.contains(task_flag))
                    })
                };
                let label = after_capture_task_description(task_flag);
                also_col = also_col.child(
                    view()
                        .opacity(move || if enabled() { 1.0_f32 } else { 0.45_f32 })
                        .child(check_item(t, label, checked, move || {
                            if !enabled() {
                                return;
                            }
                            flow.after_capture_slot.update(|slot| {
                                if let Some(s) = slot {
                                    s.capture_extras
                                        .set(task_flag, !s.capture_extras.contains(task_flag));
                                }
                            });
                            flow.after_capture_rev.update(|n| *n += 1);
                        })),
                );
            }

            let mut upload_col = view().gap(px(2.0));
            let upload_enabled = move || {
                let _ = flow.after_capture_rev.get();
                flow.after_capture_slot
                    .with_untracked(|slot| slot.as_ref().is_some_and(|s| s.goal == Goal::CopyUrl))
            };
            for upload_flag in upload_list {
                let checked = move || {
                    let _ = flow.after_capture_rev.get();
                    flow.after_capture_slot.with_untracked(|slot| {
                        slot.as_ref()
                            .is_some_and(|s| s.upload_extras.contains(upload_flag))
                    })
                };
                let label = after_upload_task_description(upload_flag);
                upload_col = upload_col.child(
                    view()
                        .opacity(move || if upload_enabled() { 1.0_f32 } else { 0.45_f32 })
                        .child(check_item(t, label, checked, move || {
                            if !upload_enabled() {
                                return;
                            }
                            flow.after_capture_slot.update(|slot| {
                                if let Some(s) = slot {
                                    s.upload_extras
                                        .set(upload_flag, !s.upload_extras.contains(upload_flag));
                                }
                            });
                            flow.after_capture_rev.update(|n| *n += 1);
                        })),
                );
            }

            view()
                .flex_1()
                .bg(move || t.bg_main())
                .text_color(move || t.text())
                .child(flow_header(
                    t,
                    i::AFTER_CAPTURE_TASKS,
                    tr(m::AfterCaptureWindow_Heading),
                    Some(SharedString::from(tr(m::AfterCaptureWindow_Subtitle))),
                    None,
                ))
                .child(
                    view()
                        .flex_1()
                        .min_h(px(0.0))
                        .p(px(16.0))
                        .flex_row()
                        .gap(px(16.0))
                        .child(
                            scroll()
                                .w(px(480.0))
                                .h_full()
                                .child(
                                    view()
                                        .gap(px(10.0))
                                        .child(section_heading(t, tr(m::AfterCaptureWindow_GoalHeading)))
                                        .child(goal_cards)
                                        .child(required_card)
                                        .child(when(
                                            upload_enabled,
                                            move || {
                                                let dest_btn = button()
                                                    .on_press(move || {
                                                        let (labels, selected_dest_idx) = flow
                                                            .after_capture_slot
                                                            .with_untracked(|slot| {
                                                                slot.as_ref().map_or_else(
                                                                    || (Vec::new(), None),
                                                                    |s| {
                                                                        (
                                                                            s.destinations
                                                                                .iter()
                                                                                .map(|d| d.label.clone())
                                                                                .collect(),
                                                                            s.selected_dest,
                                                                        )
                                                                    },
                                                                )
                                                            });
                                                        let items: Vec<MenuItem> = labels
                                                            .into_iter()
                                                            .enumerate()
                                                            .map(|(idx, label)| {
                                                                MenuItem::new(label)
                                                                    .checked(
                                                                        selected_dest_idx
                                                                            == Some(idx),
                                                                    )
                                                                    .on_select(move || {
                                                                        flow.after_capture_slot
                                                                            .update(|slot| {
                                                                                if let Some(s) =
                                                                                    slot
                                                                                {
                                                                                    s.selected_dest =
                                                                                        Some(idx);
                                                                                }
                                                                            });
                                                                        flow.after_capture_rev
                                                                            .update(|n| *n += 1);
                                                                    })
                                                            })
                                                            .collect();
                                                        let _ = popup_menu(items);
                                                    })
                                                    .w_full()
                                                    .h(px(32.0))
                                                    .px(px(10.0))
                                                    .rounded(px(4.0))
                                                    .bg(move || t.control_bg())
                                                    .border_1()
                                                    .border_color(move || t.control_border())
                                                    .flex_row()
                                                    .items_center()
                                                    .justify_between()
                                                    .child(
                                                        text(move || {
                                                            let _ = flow.after_capture_rev.get();
                                                            flow.after_capture_slot.with_untracked(
                                                                |slot| {
                                                                    slot.as_ref()
                                                                        .and_then(|s| {
                                                                            s.selected_dest.and_then(
                                                                                |idx| {
                                                                                    s.destinations
                                                                                        .get(idx)
                                                                                        .map(|d| {
                                                                                            d.label
                                                                                                .clone()
                                                                                        })
                                                                                },
                                                                            )
                                                                        })
                                                                        .unwrap_or_else(|| {
                                                                            "Select destination..."
                                                                                .to_owned()
                                                                        })
                                                                },
                                                            )
                                                        })
                                                        .text_size(px(13.0))
                                                        .text_color(move || t.text()),
                                                    )
                                                    .child(
                                                        view()
                                                            .text_color(move || t.text_secondary())
                                                            .child(icon(i::CHEVRON_DOWN, 14.0)),
                                                    );
                                                card(t)
                                                    .gap(px(6.0))
                                                    .child(section_heading(
                                                        t,
                                                        tr(m::AfterCaptureWindow_Destinations),
                                                    ))
                                                    .child(dest_btn)
                                            },
                                        ))
                                        .child(
                                            card(t)
                                                .gap(px(6.0))
                                                .child(section_heading(
                                                    t,
                                                    tr(m::AfterCaptureWindow_AlsoHeading),
                                                ))
                                                .child(also_col),
                                        )
                                        .child(
                                            card(t)
                                                .gap(px(6.0))
                                                .child(section_heading(
                                                    t,
                                                    tr(m::AfterCaptureWindow_AfterUpload),
                                                ))
                                                .child(upload_col),
                                        ),
                                ),
                        )
                        .child(
                            view()
                                .flex_1()
                                .min_w(px(0.0))
                                .gap(px(10.0))
                                .child(preview_panel(
                                    t,
                                    session.preview.clone(),
                                    session.image.clone(),
                                    session.saved_path.clone(),
                                    tr(m::AfterCaptureWindow_NoPreview),
                                    tr(m::AfterCaptureWindow_CopyPreviewImage),
                                    store,
                                ))
                                .child(
                                    card(t)
                                        .gap(px(6.0))
                                        .child(section_heading(t, tr(m::AfterCaptureWindow_FileName)))
                                        .child(
                                            input()
                                                .value(move || {
                                                    let _ = flow.after_capture_rev.get();
                                                    flow.after_capture_slot.with_untracked(|slot| {
                                                        slot.as_ref()
                                                            .map(|s| s.file_name.clone())
                                                            .unwrap_or_default()
                                                    })
                                                })
                                                .on_change(move |v: &str| {
                                                    flow.after_capture_slot.update(|slot| {
                                                        if let Some(s) = slot {
                                                            s.file_name = v.to_owned();
                                                        }
                                                    });
                                                })
                                                .h(px(32.0))
                                                .px(px(10.0))
                                                .rounded(px(4.0))
                                                .bg(move || t.control_bg())
                                                .border_1()
                                                .border_color(move || t.control_border())
                                                .text_color(move || t.text()),
                                        ),
                                )
                                .child(
                                    view()
                                        .flex_row()
                                        .justify_end()
                                        .gap(px(8.0))
                                        .child(flow_action_button(
                                            t,
                                            tr(m::AfterCaptureWindow_CopyImage),
                                            ActionVariant::Secondary,
                                            !file_already_saved,
                                            move || {
                                                if let Some(live) =
                                                    flow.after_capture_slot.get_untracked()
                                                {
                                                    finish_after_capture_copy_only(store, live);
                                                }
                                            },
                                        ))
                                        .child(flow_action_button(
                                            t,
                                            tr(m::AfterCaptureWindow_Cancel),
                                            ActionVariant::Secondary,
                                            true,
                                            move || {
                                                flow.after_capture_open.set(false);
                                                flow.after_capture_slot.set(None);
                                                store.status_line.set("Capture cancelled.".to_owned());
                                            },
                                        ))
                                        .child(flow_action_button(
                                            t,
                                            tr(m::AfterCaptureWindow_Continue),
                                            ActionVariant::Primary,
                                            true,
                                            move || {
                                                if let Some(live) =
                                                    flow.after_capture_slot.get_untracked()
                                                {
                                                    finish_after_capture_continue(store, live);
                                                }
                                            },
                                        )),
                                ),
                        ),
                )
        })
}

// =============================================================================
// 2. Before upload window
// =============================================================================

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)]
pub enum BeforeUploadDataType {
    Image,
    Text,
    File,
    Url,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BeforeUploadList {
    Image,
    Text,
    File,
    UrlShortener,
}

impl BeforeUploadList {
    fn destinations(self) -> &'static sharex_core::destinations::DestinationList {
        match self {
            Self::Image => &IMAGE_DESTINATIONS,
            Self::Text => &TEXT_DESTINATIONS,
            Self::File => &FILE_DESTINATIONS,
            Self::UrlShortener => &URL_SHORTENERS,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BeforeUploadDestinationOption {
    pub label: String,
    data: BeforeUploadDataType,
    list: BeforeUploadList,
    pub name: String,
    /// A "My destinations" instance id; the built-in host fields are unused then.
    pub instance: Option<String>,
    preserve_route: bool,
}

impl BeforeUploadDestinationOption {
    pub fn select(&self, task: &mut TaskSettings) {
        if self.preserve_route {
            return;
        }
        if let Some(id) = &self.instance {
            // Destination routes outrank the built-in destination fields, so an instance has
            // to be a task route override, as in the After capture window. "Other files"
            // alone catches every file type, including custom ones.
            task.route_overrides = vec![TaskRouteOverride {
                file_type: FileTypeRef::Premade(PremadeFileType::OtherFiles).to_key(),
                instance_id: Some(id.clone()),
            }];
            return;
        }
        let name = self.name.clone();
        match (self.data, self.list) {
            (BeforeUploadDataType::Image, BeforeUploadList::Image) => task.image_destination = name,
            (BeforeUploadDataType::Image, _) => {
                task.image_destination = "FileUploader".to_owned();
                task.image_file_destination = name;
            }
            (BeforeUploadDataType::Text, BeforeUploadList::Text) => task.text_destination = name,
            (BeforeUploadDataType::Text, _) => {
                task.text_destination = "FileUploader".to_owned();
                task.text_file_destination = name;
            }
            (BeforeUploadDataType::File, _) => {
                task.image_destination = "FileUploader".to_owned();
                task.text_destination = "FileUploader".to_owned();
                task.image_file_destination = name.clone();
                task.text_file_destination = name.clone();
                task.file_destination = name;
            }
            (BeforeUploadDataType::Url, _) => task.url_shortener_destination = name,
        }
    }

    fn is_selected(&self, task: &TaskSettings) -> bool {
        match (self.data, self.list) {
            (BeforeUploadDataType::Image, BeforeUploadList::Image) => {
                task.image_destination == self.name
            }
            (BeforeUploadDataType::Image, _) => {
                task.image_destination == "FileUploader" && task.image_file_destination == self.name
            }
            (BeforeUploadDataType::Text, BeforeUploadList::Text) => {
                task.text_destination == self.name
            }
            (BeforeUploadDataType::Text, _) => {
                task.text_destination == "FileUploader" && task.text_file_destination == self.name
            }
            (BeforeUploadDataType::File, _) => task.file_destination == self.name,
            (BeforeUploadDataType::Url, _) => task.url_shortener_destination == self.name,
        }
    }
}

fn before_custom_selected(list: BeforeUploadList, config: &UploadersConfig) -> Option<i32> {
    match list {
        BeforeUploadList::Image => Some(config.custom_image_uploader_selected),
        BeforeUploadList::Text => Some(config.custom_text_uploader_selected),
        BeforeUploadList::File => Some(config.custom_file_uploader_selected),
        BeforeUploadList::UrlShortener => Some(config.custom_url_shortener_selected),
    }
}

fn before_is_custom(name: &str) -> bool {
    matches!(
        name,
        "CustomImageUploader" | "CustomTextUploader" | "CustomFileUploader" | "CustomURLShortener"
    )
}

fn before_is_valid(list: BeforeUploadList, name: &str, config: &UploadersConfig) -> bool {
    let not_empty = |s: &str| !s.is_empty();
    if before_is_custom(name) {
        let index = before_custom_selected(list, config).unwrap_or(-1);
        return usize::try_from(index).is_ok_and(|idx| idx < config.custom_uploaders_list.len());
    }
    match list {
        BeforeUploadList::UrlShortener => match name {
            "BITLY" => config.bitly_oauth2_info.as_ref().is_some_and(|i| i.is_authorized()),
            "YOURLS" => {
                not_empty(&config.yourls_api_url)
                    && (not_empty(&config.yourls_signature)
                        || (not_empty(&config.yourls_username)
                            && not_empty(&config.yourls_password)))
            }
            "Polr" => not_empty(&config.polr_api_hostname) && not_empty(&config.polr_api_key),
            "FirebaseDynamicLinks" => {
                not_empty(&config.firebase_web_api_key)
                    && not_empty(&config.firebase_dynamic_link_domain)
            }
            "Kutt" => config.kutt_settings.api_key.as_deref().is_some_and(not_empty),
            _ => true,
        },
        _ => sharex_uploaders::instance_validate::validate_uploader_config(name, config).is_ok(),
    }
}

fn before_label(
    list: BeforeUploadList,
    name: &'static str,
    task: &TaskSettings,
    config: &UploadersConfig,
) -> String {
    let fallback = list.destinations().describe(name).to_owned();
    if !before_is_custom(name) {
        return fallback;
    }
    let count = config.custom_uploaders_list.len() as i32;
    let mut index = before_custom_selected(list, config).unwrap_or(-1);
    if index < 0 {
        return fallback;
    }
    if task.override_custom_uploader {
        let i = task.custom_uploader_index;
        index = if (0..count).contains(&i) { i } else { 0 };
    }
    usize::try_from(index)
        .ok()
        .and_then(|idx| config.custom_uploaders_list.get(idx))
        .map(|item| tr(m::BeforeUploadWindow_CustomUploader).replace("{0}", &item.display_name()))
        .unwrap_or(fallback)
}

/// Lists compatible My destinations and preselects the actual normal route.
/// Keeps an unlisted normal route as a non-overriding choice.
/// URL shorteners have no instances.
pub fn before_upload_options(
    data: BeforeUploadDataType,
    task: &TaskSettings,
    config: &UploadersConfig,
    routes: &FileTypeRouteTable,
    file_name: &str,
) -> (Vec<BeforeUploadDestinationOption>, Option<usize>) {
    let routed_kind = match data {
        BeforeUploadDataType::Image => Some((PremadeFileType::Images, DataKind::Image)),
        BeforeUploadDataType::Text => Some((PremadeFileType::Text, DataKind::Text)),
        BeforeUploadDataType::File => Some((
            PremadeFileType::from_extension(&file_name_extension(file_name)),
            DataKind::File,
        )),
        BeforeUploadDataType::Url => None,
    };
    if let Some((premade, kind)) = routed_kind {
        let instances = routes.compatible_instances_for(&FileTypeRef::Premade(premade));
        if !instances.is_empty() {
            let defaults = Destinations {
                image: task.image_destination.clone(),
                image_file: task.image_file_destination.clone(),
                text: task.text_destination.clone(),
                text_file: task.text_file_destination.clone(),
                file: task.file_destination.clone(),
                url_shortener: task.url_shortener_destination.clone(),
            };
            let normal_route = resolve_upload_route_for_task(
                config,
                &defaults,
                routes,
                &task.route_overrides,
                &[],
                None,
                kind,
                file_name,
            );
            let routed = match &normal_route {
                RouteOutcome::Resolved(resolution) => resolution.instance_id.as_deref(),
                RouteOutcome::BrokenRoute { .. } => None,
            };
            let selected = instances
                .iter()
                .position(|i| routed == Some(i.id.as_str()));
            let mut options: Vec<_> = instances
                .into_iter()
                .map(|instance| BeforeUploadDestinationOption {
                    label: instance.name.clone(),
                    data,
                    list: BeforeUploadList::File,
                    name: String::new(),
                    instance: Some(instance.id.clone()),
                    preserve_route: false,
                })
                .collect();
            if selected.is_none() {
                // Keep the actual route, even if broken; the resolver must report
                // its normal error rather than redirect to a different instance.
                options.insert(0, BeforeUploadDestinationOption {
                    label: normal_route.host_name(),
                    data,
                    list: BeforeUploadList::File,
                    name: String::new(),
                    instance: None,
                    preserve_route: true,
                });
                return (options, Some(0));
            }
            return (options, selected);
        }
    }
    let lists: &[BeforeUploadList] = match data {
        BeforeUploadDataType::Image => &[BeforeUploadList::Image, BeforeUploadList::File],
        BeforeUploadDataType::Text => &[BeforeUploadList::Text, BeforeUploadList::File],
        BeforeUploadDataType::File => &[BeforeUploadList::File],
        BeforeUploadDataType::Url => &[BeforeUploadList::UrlShortener],
    };
    let mut out = Vec::new();
    for list in lists {
        for name in list.destinations().names() {
            if (*list == BeforeUploadList::Image || *list == BeforeUploadList::Text)
                && name == "FileUploader"
            {
                continue;
            }
            if !before_is_valid(*list, name, config) {
                continue;
            }
            out.push(BeforeUploadDestinationOption {
                label: before_label(*list, name, task, config),
                data,
                list: *list,
                name: name.to_owned(),
                instance: None,
                preserve_route: false,
            });
        }
    }
    let selected = out.iter().position(|o| o.is_selected(task));
    (out, selected)
}

#[derive(Clone)]
pub enum BeforeUploadPayload {
    CapturedImage {
        entry_id: u64,
        img: Arc<RgbaImage>,
        file_name: String,
        delete_after_path: Option<PathBuf>,
    },
    FilePath {
        path: PathBuf,
    },
}

#[derive(Clone)]
#[allow(dead_code)]
pub struct BeforeUploadSession {
    pub data_type: BeforeUploadDataType,
    pub target_name: String,
    pub preview: Option<(ImageSrc, u32, u32)>,
    pub rgba: Option<Arc<RgbaImage>>,
    pub file_path: Option<PathBuf>,
    pub task: TaskSettings,
    pub options: Vec<BeforeUploadDestinationOption>,
    pub selected: Option<usize>,
    initial_selected: Option<usize>,
    pub payload: BeforeUploadPayload,
}

pub fn open_before_upload_for_capture(
    store: AppStore,
    entry_id: u64,
    img: RgbaImage,
    file_name: String,
    delete_after_path: Option<PathBuf>,
    task: TaskSettings,
) {
    let w = img.width();
    let h = img.height();
    let preview = Some((ImageSrc::rgba(w, h, img.as_raw().clone()), w, h));
    let rgba = Arc::new(img);
    let config = load_uploaders();
    let routes = store.routes_snapshot();
    let (options, selected) = before_upload_options(
        BeforeUploadDataType::Image,
        &task,
        &config,
        &routes,
        &file_name,
    );
    let session = BeforeUploadSession {
        data_type: BeforeUploadDataType::Image,
        target_name: file_name.clone(),
        preview,
        rgba: Some(rgba.clone()),
        file_path: None,
        task,
        options,
        selected,
        initial_selected: selected,
        payload: BeforeUploadPayload::CapturedImage {
            entry_id,
            img: rgba,
            file_name,
            delete_after_path,
        },
    };
    store.flow.before_upload_slot.set(Some(session));
    store.flow.before_upload_rev.update(|n| *n += 1);
    store.flow.before_upload_open.set(true);
    store
        .status_line
        .set("Before upload window open.".to_owned());
}

pub fn open_before_upload_for_file(store: AppStore, path: PathBuf, task: TaskSettings) {
    let name = path_file_name(&path);
    let data_type = if IMAGE_EXTENSIONS
        .iter()
        .any(|ext| ext.eq_ignore_ascii_case(&file_name_extension(&name)))
    {
        BeforeUploadDataType::Image
    } else if sharex_core::files::is_text_file(&path) {
        BeforeUploadDataType::Text
    } else {
        BeforeUploadDataType::File
    };
    let preview = if data_type == BeforeUploadDataType::Image {
        image::open(&path).ok().map(|dyn_img| {
            let rgba = dyn_img.to_rgba8();
            let w = rgba.width();
            let h = rgba.height();
            (ImageSrc::rgba(w, h, rgba.as_raw().clone()), w, h)
        })
    } else {
        None
    };
    let config = load_uploaders();
    let routes = store.routes_snapshot();
    let (options, selected) = before_upload_options(data_type, &task, &config, &routes, &name);
    let session = BeforeUploadSession {
        data_type,
        target_name: name,
        preview,
        rgba: None,
        file_path: Some(path.clone()),
        task,
        options,
        selected,
        initial_selected: selected,
        payload: BeforeUploadPayload::FilePath { path },
    };
    store.flow.before_upload_slot.set(Some(session));
    store.flow.before_upload_rev.update(|n| *n += 1);
    store.flow.before_upload_open.set(true);
    store
        .status_line
        .set("Before upload window open.".to_owned());
}

fn apply_before_upload_selection(
    task: &mut TaskSettings,
    options: &[BeforeUploadDestinationOption],
    initial: Option<usize>,
    selected: Option<usize>,
) {
    // The preselected route is not an override. Only a different choice is.
    if selected != initial
        && let Some(opt) = selected.and_then(|idx| options.get(idx))
    {
        opt.select(task);
    }
}

pub(super) fn confirm_before_upload(store: AppStore, mut session: BeforeUploadSession) {
    apply_before_upload_selection(
        &mut session.task,
        &session.options,
        session.initial_selected,
        session.selected,
    );
    store.flow.before_upload_open.set(false);
    store.flow.before_upload_slot.set(None);
    match session.payload {
        BeforeUploadPayload::CapturedImage {
            entry_id,
            img,
            file_name,
            delete_after_path,
        } => {
            store.dispatch_captured_image_upload(
                entry_id,
                (*img).clone(),
                file_name,
                delete_after_path,
                session.task,
            );
        }
        BeforeUploadPayload::FilePath { path } => {
            store.upload_file_path_skip_before_window(path, session.task);
        }
    }
}

pub fn before_upload_window(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let flow = store.flow;
    let mut attrs = WindowAttributes::default();
    attrs.level = Some(WindowLevel::Floating);
    attrs.min_size = Some(Some(size(px(720.0), px(460.0))));
    app_window()
        .id("before-upload")
        .title(move || { let _ = store.theme.language.get(); tr(m::BeforeUploadWindow_Title) })
        .default_size(size(px(900.0), px(560.0)))
        .default_position(WindowPosition::Center)
        .attributes(attrs)
        .open(move || flow.before_upload_open.get())
        .on_close_press(move |_| {
            flow.before_upload_open.set(false);
            flow.before_upload_slot.set(None);
        })
        .content(move || {
            let Some(session) = flow.before_upload_slot.get_untracked() else {
                return view().flex_1();
            };

            let mut radios = view().gap(px(4.0));
            for (idx, opt) in session.options.iter().enumerate() {
                let is_active = move || {
                    let _ = flow.before_upload_rev.get();
                    flow.before_upload_slot
                        .with_untracked(|slot| slot.as_ref().is_some_and(|s| s.selected == Some(idx)))
                };
                let label = opt.label.clone();
                radios = radios.child(
                    button()
                        .on_press(move || {
                            flow.before_upload_slot.update(|slot| {
                                if let Some(s) = slot {
                                    s.selected = Some(idx);
                                }
                            });
                            flow.before_upload_rev.update(|n| *n += 1);
                        })
                        .w_full()
                        .h(px(34.0))
                        .px(px(10.0))
                        .rounded(px(6.0))
                        .bg(move || if is_active() { t.accent() } else { t.control_bg() })
                        .border_1()
                        .border_color(move || {
                            if is_active() {
                                t.accent_border()
                            } else {
                                t.control_border()
                            }
                        })
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(radio_dot(t, is_active))
                        .child(text(label).text_size(px(13.0)).text_color(move || {
                            if is_active() { t.accent_fg() } else { t.text() }
                        })),
                );
            }

            let header = dynamic(move || {
                let _ = flow.before_upload_rev.get();
                let prompt = flow.before_upload_slot.with_untracked(|slot| {
                    let Some(s) = slot.as_ref() else {
                        return tr(m::BeforeUploadWindow_ChooseDestination).to_owned();
                    };
                    if let Some(opt) = s.selected.and_then(|idx| s.options.get(idx)) {
                        tr(m::BeforeUploadWindow_UploadPrompt)
                            .replace("{0}", &s.target_name)
                            .replace("{1}", &opt.label)
                    } else {
                        tr(m::BeforeUploadWindow_ChooseDestination).to_owned()
                    }
                });
                flow_header(
                    t,
                    i::UPLOAD,
                    tr(m::BeforeUploadWindow_Heading),
                    Some(SharedString::from(prompt)),
                    None,
                )
            });

            view()
                .flex_1()
                .bg(move || t.bg_main())
                .text_color(move || t.text())
                .child(header)
                .child(
                    view()
                        .flex_1()
                        .min_h(px(0.0))
                        .p(px(16.0))
                        .flex_row()
                        .gap(px(16.0))
                        .child(
                            card(t)
                                .w(px(360.0))
                                .h_full()
                                .gap(px(8.0))
                                .child(section_heading(t, tr(m::BeforeUploadWindow_Destination)))
                                .child(scroll().flex_1().child(radios)),
                        )
                        .child(
                            view()
                                .flex_1()
                                .min_w(px(0.0))
                                .gap(px(10.0))
                                .child(preview_panel(
                                    t,
                                    session.preview.clone(),
                                    session.rgba.clone(),
                                    session.file_path.clone(),
                                    tr(m::BeforeUploadWindow_NoPreview),
                                    tr(m::BeforeUploadWindow_CopyPreviewImage),
                                    store,
                                ))
                                .child(
                                    view()
                                        .flex_row()
                                        .justify_end()
                                        .gap(px(8.0))
                                        .child(flow_action_button(
                                            t,
                                            tr(m::BeforeUploadWindow_Cancel),
                                            ActionVariant::Secondary,
                                            true,
                                            move || {
                                                flow.before_upload_open.set(false);
                                                flow.before_upload_slot.set(None);
                                                store
                                                    .status_line
                                                    .set("Upload cancelled.".to_owned());
                                            },
                                        ))
                                        .child(flow_action_button(
                                            t,
                                            tr(m::BeforeUploadWindow_Upload),
                                            ActionVariant::Primary,
                                            true,
                                            move || {
                                                if let Some(live) =
                                                    flow.before_upload_slot.get_untracked()
                                                {
                                                    confirm_before_upload(store, live);
                                                }
                                            },
                                        )),
                                ),
                        ),
                )
        })
}

// =============================================================================
// 3. After upload window
// =============================================================================

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkFormat {
    Url,
    ForumImage,
    HtmlImage,
    WikiImage,
    ShortenedUrl,
    ForumLinkedImage,
    HtmlLinkedImage,
    WikiLinkedImage,
    ThumbnailUrl,
    LocalFilePath,
    LocalFilePathUri,
}

impl LinkFormat {
    pub const ALL: [Self; 11] = [
        Self::Url,
        Self::ForumImage,
        Self::HtmlImage,
        Self::WikiImage,
        Self::ShortenedUrl,
        Self::ForumLinkedImage,
        Self::HtmlLinkedImage,
        Self::WikiLinkedImage,
        Self::ThumbnailUrl,
        Self::LocalFilePath,
        Self::LocalFilePathUri,
    ];

    fn is_image(self) -> bool {
        matches!(
            self,
            Self::HtmlImage
                | Self::HtmlLinkedImage
                | Self::ForumImage
                | Self::ForumLinkedImage
                | Self::WikiImage
                | Self::WikiLinkedImage
        )
    }

    fn group(self) -> &'static str {
        match self {
            Self::ForumImage | Self::ForumLinkedImage => tr(m::AfterUploadWindow_GroupForums),
            Self::HtmlImage | Self::HtmlLinkedImage => "HTML",
            Self::WikiImage | Self::WikiLinkedImage => "Wiki",
            Self::LocalFilePath | Self::LocalFilePathUri => tr(m::AfterUploadWindow_GroupLocal),
            _ => tr(m::AfterUploadWindow_GroupLinks),
        }
    }

    fn description(self) -> &'static str {
        tr(match self {
            Self::Url => u::LinkFormatEnum_URL,
            Self::ForumImage => u::LinkFormatEnum_ForumImage,
            Self::HtmlImage => u::LinkFormatEnum_HTMLImage,
            Self::WikiImage => u::LinkFormatEnum_WikiImage,
            Self::ShortenedUrl => u::LinkFormatEnum_ShortenedURL,
            Self::ForumLinkedImage => u::LinkFormatEnum_ForumLinkedImage,
            Self::HtmlLinkedImage => u::LinkFormatEnum_HTMLLinkedImage,
            Self::WikiLinkedImage => u::LinkFormatEnum_WikiLinkedImage,
            Self::ThumbnailUrl => u::LinkFormatEnum_ThumbnailURL,
            Self::LocalFilePath => u::LinkFormatEnum_LocalFilePath,
            Self::LocalFilePathUri => u::LinkFormatEnum_LocalFilePathUri,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FormatItem {
    pub group: String,
    pub description: String,
    pub text: String,
}

pub fn file_uri(path: &Path) -> String {
    let text = path.to_string_lossy();
    let text = if std::path::MAIN_SEPARATOR == '\\' {
        text.replace('\\', "/")
    } else {
        text.into_owned()
    };
    let (prefix, rest) = match text.strip_prefix("//") {
        Some(unc) => ("file://", unc.to_owned()),
        None if text.starts_with('/') => ("file://", text),
        None => ("file:///", text),
    };
    let mut out = String::from(prefix);
    for b in rest.bytes() {
        let keep = b.is_ascii_alphanumeric() || b"-._~!$&'()*+,;=:@/[]".contains(&b);
        if keep {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

pub fn is_image_url(url: &str) -> bool {
    let ext = file_name_extension(url);
    IMAGE_EXTENSIONS
        .iter()
        .any(|e| e.eq_ignore_ascii_case(&ext))
}

pub fn create_after_upload_formats(
    entry: &CaptureEntry,
    custom: &[ClipboardFormat],
    exists: &dyn Fn(&Path) -> bool,
) -> Vec<FormatItem> {
    let mut formats = Vec::new();
    let url = entry.url.as_deref().unwrap_or_default();
    let image_url = is_image_url(url);
    let mut parser = NameParser::new(NameParserType::Default);
    let mut add = |group: &str, description: &str, text: String| {
        if !text.is_empty() {
            formats.push(FormatItem {
                group: group.to_owned(),
                description: description.to_owned(),
                text,
            });
        }
    };
    let path = entry.path.as_deref().map(Path::new);
    for fmt in LinkFormat::ALL {
        if !image_url && fmt.is_image() {
            continue;
        }
        let text = match fmt {
            LinkFormat::Url => url.to_owned(),
            LinkFormat::ShortenedUrl => entry.shortened_url.clone().unwrap_or_default(),
            LinkFormat::ForumImage => upload_info(&mut parser, pattern::FORUM_IMAGE, entry),
            LinkFormat::HtmlImage => upload_info(&mut parser, pattern::HTML_IMAGE, entry),
            LinkFormat::WikiImage => upload_info(&mut parser, pattern::WIKI_IMAGE, entry),
            LinkFormat::ForumLinkedImage => {
                upload_info(&mut parser, pattern::FORUM_LINKED_IMAGE, entry)
            }
            LinkFormat::HtmlLinkedImage => {
                upload_info(&mut parser, pattern::HTML_LINKED_IMAGE, entry)
            }
            LinkFormat::WikiLinkedImage => {
                upload_info(&mut parser, pattern::WIKI_LINKED_IMAGE, entry)
            }
            LinkFormat::ThumbnailUrl => entry.thumbnail_url.clone().unwrap_or_default(),
            LinkFormat::LocalFilePath => path
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default(),
            LinkFormat::LocalFilePathUri => path
                .filter(|p| !p.as_os_str().is_empty() && exists(p))
                .map(file_uri)
                .unwrap_or_default(),
        };
        add(fmt.group(), fmt.description(), text);
    }
    if image_url {
        for cf in custom {
            add(
                tr(m::AfterUploadWindow_GroupCustom),
                &cf.description,
                upload_info(&mut parser, &cf.format, entry),
            );
        }
    }
    formats
}

#[derive(Clone)]
pub struct AfterUploadSession {
    pub entry: CaptureEntry,
    pub formats: Vec<FormatItem>,
    pub selected: usize,
    pub file_exists: bool,
    pub title: String,
    pub subtitle: String,
    pub auto_close: bool,
}

pub fn open_after_upload_window(store: AppStore, entry: CaptureEntry, auto_close: bool) {
    let custom = load_app_config().clipboard_content_formats;
    let formats = create_after_upload_formats(&entry, &custom, &|p| p.is_file());
    let file_path_opt = entry.path.as_deref().map(PathBuf::from);
    let file_exists = file_path_opt.as_deref().is_some_and(|p| p.is_file());
    let name = file_path_opt
        .as_deref()
        .filter(|p| p.is_file())
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| entry.label.clone());
    let title = format!("{} - {name}", tr(m::AfterUploadWindow_Title));
    let subtitle = entry
        .url
        .clone()
        .filter(|u| !u.is_empty())
        .unwrap_or_else(|| entry.label.clone());
    let session = AfterUploadSession {
        entry,
        formats,
        selected: 0,
        file_exists,
        title,
        subtitle,
        auto_close,
    };
    store.flow.after_upload_slot.set(Some(session));
    store.flow.after_upload_rev.update(|n| *n += 1);
    store.flow.after_upload_open.set(true);
    store.status_line.set("After upload window open.".to_owned());
    if auto_close && !headless() {
        let flow = store.flow;
        spawn(async move {
            timer(Duration::from_secs(60)).await;
            flow.after_upload_open.set(false);
            flow.after_upload_slot.set(None);
        });
    }
}

pub fn after_upload_window(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let flow = store.flow;
    let mut attrs = WindowAttributes::default();
    attrs.min_size = Some(Some(size(px(720.0), px(460.0))));
    app_window()
        .id("after-upload")
        .title(move || {
            let _ = flow.after_upload_rev.get();
            flow.after_upload_slot
                .with_untracked(|s| s.as_ref().map(|x| x.title.clone()))
                .unwrap_or_else(|| tr(m::AfterUploadWindow_Title).to_owned())
        })
        .default_size(size(px(900.0), px(560.0)))
        .default_position(WindowPosition::Center)
        .attributes(attrs)
        .open(move || flow.after_upload_open.get())
        .on_close_press(move |_| {
            flow.after_upload_open.set(false);
            flow.after_upload_slot.set(None);
        })
        .content(move || {
            let _ = flow.after_upload_rev.get();
            let Some(session) = flow.after_upload_slot.get_untracked() else {
                return view().flex_1();
            };
            let entry = session.entry.clone();
            let preview = entry.image_preview.clone();
            let file_path = entry.path.as_deref().map(PathBuf::from);
            let url_opt = entry.url.clone().filter(|u| !u.is_empty());
            let has_image =
                preview.is_some() || (session.file_exists && entry.data_kind == DataKind::Image);
            let has_selected_format = session
                .formats
                .get(session.selected)
                .is_some_and(|f| !f.text.is_empty());
            let has_url = url_opt.is_some();
            let file_exists = session.file_exists;

            let mut list_col = view().gap(px(4.0));
            for (idx, item) in session.formats.iter().enumerate() {
                let selected = move || {
                    let _ = flow.after_upload_rev.get();
                    flow.after_upload_slot
                        .with_untracked(|slot| slot.as_ref().is_some_and(|s| s.selected == idx))
                };
                let group = item.group.clone();
                let desc = item.description.clone();
                let text_val = item.text.clone();
                list_col = list_col.child(
                    button()
                        .on_press(move || {
                            flow.after_upload_slot.update(|slot| {
                                if let Some(s) = slot {
                                    s.selected = idx;
                                }
                            });
                            flow.after_upload_rev.update(|n| *n += 1);
                        })
                        .w_full()
                        .px(px(10.0))
                        .py(px(6.0))
                        .rounded(px(5.0))
                        .bg(move || if selected() { t.accent() } else { t.control_bg() })
                        .border_1()
                        .border_color(move || {
                            if selected() {
                                t.accent_border()
                            } else {
                                t.control_border()
                            }
                        })
                        .flex_row()
                        .items_center()
                        .gap(px(10.0))
                        .child(
                            view()
                                .w(px(130.0))
                                .gap(px(1.0))
                                .child(text(group).text_size(px(11.0)).text_color(move || {
                                    if selected() {
                                        t.accent_fg()
                                    } else {
                                        t.text_secondary()
                                    }
                                }))
                                .child(text(desc).text_size(px(12.0)).text_color(move || {
                                    if selected() { t.accent_fg() } else { t.text() }
                                })),
                        )
                        .child(
                            view()
                                .flex_1()
                                .min_w(px(0.0))
                                .child(text(text_val).text_size(px(12.0)).text_color(move || {
                                    if selected() {
                                        t.accent_fg()
                                    } else {
                                        t.text_secondary()
                                    }
                                })),
                        ),
                );
            }

            let file_path_copy = file_path.clone();
            let file_path_open = file_path.clone();
            let file_path_folder = file_path.clone();
            let url_open = url_opt.clone().unwrap_or_default();

            view()
                .flex_1()
                .bg(move || t.bg_main())
                .text_color(move || t.text())
                .child(flow_header(
                    t,
                    i::CIRCLE_CHECK,
                    tr(m::AfterUploadWindow_UploadComplete),
                    Some(SharedString::from(session.subtitle.clone())),
                    None,
                ))
                .child(
                    view()
                        .flex_1()
                        .min_h(px(0.0))
                        .p(px(16.0))
                        .flex_row()
                        .gap(px(16.0))
                        .child(
                            card(t)
                                .flex_1()
                                .h_full()
                                .gap(px(8.0))
                                .child(section_heading(
                                    t,
                                    tr(m::AfterUploadWindow_ClipboardFormats),
                                ))
                                .child(scroll().flex_1().child(list_col)),
                        )
                        .child(
                            view()
                                .w(px(360.0))
                                .gap(px(10.0))
                                .child(preview_panel(
                                    t,
                                    preview,
                                    None,
                                    file_path,
                                    tr(m::AfterUploadWindow_NoPreview),
                                    tr(m::AfterUploadWindow_CopyPreviewImage),
                                    store,
                                ))
                                .child(
                                    view()
                                        .flex_row()
                                        .flex_wrap()
                                        .justify_end()
                                        .gap(px(8.0))
                                        .child(flow_action_button(
                                            t,
                                            tr(m::AfterUploadWindow_CopyImage),
                                            ActionVariant::Secondary,
                                            has_image,
                                            move || {
                                                copy_preview_to_clipboard(
                                                    None,
                                                    file_path_copy.as_deref(),
                                                    store,
                                                );
                                            },
                                        ))
                                        .child(flow_action_button(
                                            t,
                                            tr(m::AfterUploadWindow_CopySelectedFormat),
                                            ActionVariant::Primary,
                                            has_selected_format,
                                            move || {
                                                let selected_text = flow
                                                    .after_upload_slot
                                                    .with_untracked(|slot| {
                                                        slot.as_ref()
                                                            .and_then(|s| s.formats.get(s.selected))
                                                            .map(|f| f.text.clone())
                                                            .unwrap_or_default()
                                                    });
                                                if selected_text.is_empty() {
                                                    return;
                                                }
                                                if !headless() {
                                                    let _ = sharex_core::clipboard::copy_text(&selected_text);
                                                }
                                                store.status_line.set(format!(
                                                    "Copied: {}",
                                                    selected_text
                                                ));
                                            },
                                        ))
                                        .child(flow_action_button(
                                            t,
                                            tr(m::AfterUploadWindow_OpenLink),
                                            ActionVariant::Secondary,
                                            has_url,
                                            move || {
                                                if !url_open.is_empty() {
                                                    store.open_external_url(&url_open);
                                                }
                                            },
                                        ))
                                        .child(flow_action_button(
                                            t,
                                            tr(m::AfterUploadWindow_OpenFile),
                                            ActionVariant::Secondary,
                                            file_exists,
                                            move || {
                                                if let Some(ref p) = file_path_open {
                                                    crate::flow_diagnostics::open_existing_file(store, p);
                                                }
                                            },
                                        ))
                                        .child(flow_action_button(
                                            t,
                                            tr(m::AfterUploadWindow_OpenContainingFolder),
                                            ActionVariant::Secondary,
                                            file_exists,
                                            move || {
                                                if let Some(ref p) = file_path_folder
                                                    && !headless()
                                                {
                                                    sharex_core::shell::show_in_explorer(p);
                                                }
                                            },
                                        ))
                                        .child(flow_action_button(
                                            t,
                                            tr(m::AfterUploadWindow_Close),
                                            ActionVariant::Secondary,
                                            true,
                                            move || {
                                                flow.after_upload_open.set(false);
                                                flow.after_upload_slot.set(None);
                                            },
                                        )),
                                ),
                        ),
                )
        })
}

// =============================================================================
// 4. File exists window
// =============================================================================

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileExistAnswer {
    NewName(String),
    Overwrite,
    UniqueName,
    Cancel,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileExistInfo {
    pub path: PathBuf,
    pub stem: String,
    pub extension: String,
    pub unique: PathBuf,
}

impl FileExistInfo {
    pub fn new(path: PathBuf) -> Self {
        let unique = task_helpers::unique_file_path(&path);
        let stem = file_stem(&path);
        let ext = file_name_extension(&path_file_name(&path));
        let extension = if ext.is_empty() {
            String::new()
        } else {
            format!(".{ext}")
        };
        Self {
            path,
            stem,
            extension,
            unique,
        }
    }

    pub fn new_file_name(&self, text: &str) -> String {
        if text.is_empty() {
            String::new()
        } else {
            format!("{text}{}", self.extension)
        }
    }

    pub fn can_use_new_name(&self, text: &str) -> bool {
        !text.is_empty() && !text.eq_ignore_ascii_case(&self.stem)
    }

    pub fn resolve(&self, answer: &FileExistAnswer, exists: impl Fn(&Path) -> bool) -> Option<PathBuf> {
        match answer {
            FileExistAnswer::NewName(text) => {
                let file = self.new_file_name(text);
                if file.is_empty() {
                    None
                } else {
                    Some(
                        self.path
                            .parent()
                            .map_or_else(|| PathBuf::from(&file), |d| d.join(&file)),
                    )
                }
            }
            FileExistAnswer::Overwrite => Some(self.path.clone()),
            FileExistAnswer::UniqueName => Some(if exists(&self.unique) {
                task_helpers::unique_file_path(&self.path)
            } else {
                self.unique.clone()
            }),
            FileExistAnswer::Cancel => None,
        }
    }
}

#[derive(Clone)]
pub struct PendingCaptureSave {
    pub img: Arc<RgbaImage>,
    pub prefix: String,
    pub task: TaskSettings,
    pub copy: bool,
}

/// What the File exists window saves once it has an answer.
#[derive(Clone)]
pub(crate) enum PendingSave {
    Capture(PendingCaptureSave),
    Thumbnail(crate::capture_thumbnail::PendingThumbnail),
}

#[derive(Clone)]
pub struct FileExistSession {
    pub info: FileExistInfo,
    pub name_input: String,
    pub(crate) pending: PendingSave,
}

pub(crate) fn open_file_exist_window(
    store: AppStore,
    path: PathBuf,
    pending: PendingSave,
) {
    let info = FileExistInfo::new(path);
    let session = FileExistSession {
        name_input: info.stem.clone(),
        info,
        pending,
    };
    store.flow.file_exist_slot.set(Some(session));
    store.flow.file_exist_rev.update(|n| *n += 1);
    store.flow.file_exist_open.set(true);
    store.status_line.set("File exists prompt open.".to_owned());
}

pub(crate) fn complete_file_exist(store: AppStore, answer: FileExistAnswer) {
    let Some(session) = store.flow.file_exist_slot.get_untracked() else {
        return;
    };
    let resolved = session.info.resolve(&answer, |p| p.exists());
    store.flow.file_exist_open.set(false);
    store.flow.file_exist_slot.set(None);
    match session.pending {
        PendingSave::Capture(pending) => {
            let target = resolved.map_or_else(|| CaptureTarget::kept(&session.info.path), CaptureTarget::File);
            store.complete_pending_capture_after_file_exist(pending, target);
        }
        PendingSave::Thumbnail(pending) => {
            if let Some(path) = resolved {
                crate::capture_thumbnail::save(store, pending, path);
            }
        }
    }
}

pub fn file_exist_window(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let flow = store.flow;
    let mut attrs = WindowAttributes::default();
    attrs.level = Some(WindowLevel::Floating);
    attrs.resizable = Some(false);
    app_window()
        .id("file-exist")
        .title(move || { let _ = store.theme.language.get(); tr(m::FileExistWindow_Title) })
        .default_size(size(px(580.0), px(390.0)))
        .default_position(WindowPosition::Center)
        .attributes(attrs)
        .open(move || flow.file_exist_open.get())
        .on_close_press(move |_| {
            complete_file_exist(store, FileExistAnswer::Cancel);
        })
        .content(move || {
            if flow.file_exist_slot.with_untracked(Option::is_none) {
                return view().flex_1();
            }
            // Read live: an answer can open the next question while the window stays open.
            let file_text = move |read: fn(&FileExistInfo) -> String| {
                move || {
                    let _ = flow.file_exist_rev.get();
                    flow.file_exist_slot
                        .with_untracked(|slot| slot.as_ref().map(|s| read(&s.info)).unwrap_or_default())
                }
            };
            let can_new = move || {
                let _ = flow.file_exist_rev.get();
                flow.file_exist_slot.with_untracked(|slot| {
                    slot.as_ref()
                        .is_some_and(|s| s.info.can_use_new_name(&s.name_input))
                })
            };

            let file_btn = move |title: &'static str,
                                 subtitle: Option<fn(&FileExistInfo) -> String>,
                                 enabled: bool,
                                 variant: ActionVariant,
                                 on_press: Box<dyn Fn()>| {
                button()
                    .disabled(move || !enabled)
                    .on_press(move || {
                        if enabled {
                            on_press();
                        }
                    })
                    .w_full()
                    .h(px(50.0))
                    .px(px(12.0))
                    .rounded(px(6.0))
                    .opacity(if enabled { 1.0 } else { 0.45 })
                    .bg(move || match variant {
                        ActionVariant::Primary => t.accent(),
                        _ => t.control_bg(),
                    })
                    .border_1()
                    .border_color(move || match variant {
                        ActionVariant::Primary => t.accent_border(),
                        _ => t.control_border(),
                    })
                    .items_start()
                    .justify_center()
                    .gap(px(2.0))
                    .child(
                        text(title)
                            .text_size(px(13.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(move || match variant {
                                ActionVariant::Primary => t.accent_fg(),
                                _ => t.text(),
                            }),
                    )
                    .children(subtitle.map(|read| {
                        text(file_text(read))
                            .text_size(px(11.0))
                            .text_color(move || match variant {
                                ActionVariant::Primary => t.accent_fg(),
                                _ => t.text_secondary(),
                            })
                    }))
            };

            let use_new_name_btn = button()
                .disabled(move || !can_new())
                .on_press(move || {
                    if !can_new() {
                        return;
                    }
                    let typed = flow.file_exist_slot.with_untracked(|slot| {
                        slot.as_ref()
                            .map(|s| s.name_input.clone())
                            .unwrap_or_default()
                    });
                    complete_file_exist(store, FileExistAnswer::NewName(typed));
                })
                .w_full()
                .h(px(50.0))
                .px(px(12.0))
                .rounded(px(6.0))
                .opacity(move || if can_new() { 1.0_f32 } else { 0.45_f32 })
                .bg(move || t.accent())
                .border_1()
                .border_color(move || t.accent_border())
                .items_start()
                .justify_center()
                .gap(px(2.0))
                .child(
                    text(tr(m::FileExistWindow_UseNewName))
                        .text_size(px(13.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || t.accent_fg()),
                )
                .child(
                    text(move || {
                        let _ = flow.file_exist_rev.get();
                        flow.file_exist_slot.with_untracked(|slot| {
                            slot.as_ref()
                                .map(|s| s.info.new_file_name(&s.name_input))
                                .unwrap_or_default()
                        })
                    })
                    .text_size(px(11.0))
                    .text_color(move || t.accent_fg()),
                );

            view()
                .flex_1()
                .bg(move || t.bg_main())
                .text_color(move || t.text())
                .child(flow_header(
                    t,
                    i::WARNING,
                    tr(m::FileExistWindow_FileAlreadyExists),
                    Some(SharedString::from(tr(m::FileExistWindow_Instruction))),
                    None,
                ))
                .child(
                    view()
                        .flex_1()
                        .p(px(16.0))
                        .gap(px(10.0))
                        .child(
                            card(t).child(
                                text(file_text(|info| info.path.to_string_lossy().into_owned()))
                                    .text_size(px(12.0))
                                    .text_color(move || t.text_secondary()),
                            ),
                        )
                        .child(
                            view()
                                .gap(px(4.0))
                                .child(
                                    text(tr(m::FileExistWindow_NewFileName))
                                        .text_size(px(12.0))
                                        .text_color(move || t.text_secondary()),
                                )
                                .child(
                                    input()
                                        .value(move || {
                                            let _ = flow.file_exist_rev.get();
                                            flow.file_exist_slot.with_untracked(|slot| {
                                                slot.as_ref()
                                                    .map(|s| s.name_input.clone())
                                                    .unwrap_or_default()
                                            })
                                        })
                                        .on_change(move |v: &str| {
                                            flow.file_exist_slot.update(|slot| {
                                                if let Some(s) = slot {
                                                    s.name_input = v.to_owned();
                                                }
                                            });
                                            flow.file_exist_rev.update(|n| *n += 1);
                                        })
                                        .h(px(32.0))
                                        .px(px(10.0))
                                        .rounded(px(4.0))
                                        .bg(move || t.control_bg())
                                        .border_1()
                                        .border_color(move || t.control_border())
                                        .text_color(move || t.text()),
                                ),
                        )
                        .child(use_new_name_btn)
                        .child(file_btn(
                            tr(m::FileExistWindow_Overwrite),
                            Some(|info| path_file_name(&info.path)),
                            true,
                            ActionVariant::Secondary,
                            Box::new(move || complete_file_exist(store, FileExistAnswer::Overwrite)),
                        ))
                        .child(file_btn(
                            tr(m::FileExistWindow_UseUniqueName),
                            Some(|info| path_file_name(&info.unique)),
                            true,
                            ActionVariant::Secondary,
                            Box::new(move || {
                                complete_file_exist(store, FileExistAnswer::UniqueName);
                            }),
                        ))
                        .child(file_btn(
                            tr(m::FileExistWindow_Cancel),
                            None,
                            true,
                            ActionVariant::Ghost,
                            Box::new(move || complete_file_exist(store, FileExistAnswer::Cancel)),
                        )),
                )
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn after_capture_lists_my_destinations_and_the_pick_is_routed_to() {
        let config = UploadersConfig::default();
        let mut table = FileTypeRouteTable::default();
        for (id, name, uploader) in [("s3", "My S3", "AmazonS3"), ("fish", "img.fish", "ImgFish")] {
            table.instances.push(sharex_uploaders::DestinationInstance {
                id: id.into(),
                name: name.into(),
                uploader: uploader.into(),
                settings: Default::default(),
                accepts: vec![PremadeFileType::Images],
                secret_ref: None,
            });
        }
        table
            .set_destination_route(FileTypeRef::Premade(PremadeFileType::Images), "s3")
            .unwrap();
        let mut task = TaskSettings::default();
        let (options, selected) = after_capture_destination_options(&task, &config, &table);
        let labels: Vec<_> = options.iter().map(|o| o.label.as_str()).collect();
        assert_eq!(labels, ["My S3", "img.fish"]);
        assert_eq!(selected, Some(0));

        options[1].select(&mut task);
        assert_eq!(
            after_capture_destination_options(&task, &config, &table).1,
            Some(1)
        );
    }

    #[test]
    fn after_capture_goal_inference_and_resolution_match_gpui() {
        let goals = available_goals(true, true);
        assert_eq!(goals, vec![Goal::CopyImage, Goal::CopyFilePath, Goal::CopyUrl]);
        assert_eq!(infer_goal(AfterCaptureTasks::CopyImageToClipboard, &goals), Goal::CopyImage);
        assert_eq!(infer_goal(AfterCaptureTasks::UploadImageToHost, &goals), Goal::CopyUrl);

        let (cap, up) = resolve_after_capture(
            Goal::CopyFilePath,
            AfterCaptureTasks::DeleteFile | AfterCaptureTasks::ShowInExplorer,
            AfterUploadTasks::OpenURL,
            false,
        );
        assert!(cap.contains(AfterCaptureTasks::SaveImageToFile));
        assert!(cap.contains(AfterCaptureTasks::CopyFilePathToClipboard));
        assert!(cap.contains(AfterCaptureTasks::ShowInExplorer));
        assert!(!cap.contains(AfterCaptureTasks::DeleteFile));
        assert!(up.contains(AfterUploadTasks::OpenURL));
    }

    #[test]
    fn before_upload_lists_my_destinations_and_the_pick_is_routed_to() {
        let config = UploadersConfig::default();
        let mut table = FileTypeRouteTable::default();
        for (id, name, uploader) in [("s3", "My S3", "AmazonS3"), ("fish", "img.fish", "ImgFish")] {
            table.instances.push(sharex_uploaders::DestinationInstance {
                id: id.into(),
                name: name.into(),
                uploader: uploader.into(),
                settings: Default::default(),
                accepts: vec![PremadeFileType::Images],
                secret_ref: None,
            });
        }
        table
            .set_destination_route(FileTypeRef::Premade(PremadeFileType::Images), "s3")
            .unwrap();
        let mut task = TaskSettings::default();
        let (options, selected) = before_upload_options(
            BeforeUploadDataType::Image,
            &task,
            &config,
            &table,
            "shot.png",
        );
        let labels: Vec<_> = options.iter().map(|o| o.label.as_str()).collect();
        assert_eq!(labels, ["My S3", "img.fish"]);
        assert_eq!(selected, Some(0));

        apply_before_upload_selection(&mut task, &options, selected, selected);
        assert!(task.route_overrides.is_empty());
        apply_before_upload_selection(&mut task, &options, selected, Some(1));
        assert_eq!(
            before_upload_options(BeforeUploadDataType::Image, &task, &config, &table, "shot.png")
                .1,
            Some(1)
        );
    }

    #[test]
    fn before_upload_preserves_unlisted_builtin_and_broken_routes() {
        let config = UploadersConfig::default();
        let mut table = FileTypeRouteTable::default();
        table.instances.push(sharex_uploaders::DestinationInstance {
            id: "s3".into(),
            name: "My S3".into(),
            uploader: "AmazonS3".into(),
            settings: Default::default(),
            accepts: vec![PremadeFileType::Images],
            secret_ref: None,
        });
        for (target, broken) in [("Imgur", false), ("instance:missing", true)] {
            table.file_type_overrides = vec![sharex_uploaders::routes::FileTypeRoute {
                extension: "png".into(),
                target: target.into(),
            }];
            let original = TaskSettings::default();
            let defaults = Destinations {
                image: original.image_destination.clone(),
                image_file: original.image_file_destination.clone(),
                text: original.text_destination.clone(),
                text_file: original.text_file_destination.clone(),
                file: original.file_destination.clone(),
                url_shortener: original.url_shortener_destination.clone(),
            };
            let resolve = |task: &TaskSettings| {
                resolve_upload_route_for_task(
                    &config, &defaults, &table, &task.route_overrides,
                    &[], None, DataKind::Image, "shot.png",
                )
            };
            let normal = resolve(&original);
            assert_eq!(matches!(&normal, RouteOutcome::BrokenRoute { .. }), broken);
            let (options, selected) = before_upload_options(
                BeforeUploadDataType::Image, &original, &config, &table, "shot.png",
            );
            assert_eq!(selected, Some(0));
            assert!(options[0].preserve_route);
            assert_eq!(options[0].label, normal.host_name());
            assert_eq!(options[1].instance.as_deref(), Some("s3"));

            let mut untouched = original.clone();
            apply_before_upload_selection(&mut untouched, &options, selected, selected);
            assert_eq!(resolve(&untouched), normal);
            assert!(untouched.route_overrides.is_empty());

            let mut changed = original.clone();
            apply_before_upload_selection(&mut changed, &options, selected, Some(1));
            assert!(matches!(
                resolve(&changed),
                RouteOutcome::Resolved(r) if r.instance_id.as_deref() == Some("s3")
            ));
            assert!(original.route_overrides.is_empty());
        }
    }

    #[test]
    fn before_upload_options_and_after_upload_formats_work() {
        let mut task = TaskSettings::default();
        task.image_destination = "Imgur".to_owned();
        let mut cfg = UploadersConfig::default();
        cfg.imgur_account_type = sharex_uploaders::config::AccountType::Anonymous;
        let (opts, selected) = before_upload_options(
            BeforeUploadDataType::Image,
            &task,
            &cfg,
            &FileTypeRouteTable::default(),
            "shot.png",
        );
        assert!(!opts.is_empty());
        assert_eq!(opts[selected.unwrap()].name, "Imgur");

        let mut entry = CaptureEntry {
            id: 1,
            label: "shot.png".to_owned(),
            dimensions: "100×80".to_owned(),
            status: "Done".to_owned(),
            task_status: sharex_core::TaskStatus::Completed,
            path: Some("/tmp/shot.png".to_owned()),
            url: Some("https://i.imgur.com/shot.png".to_owned()),
            shortened_url: Some("https://bit.ly/shot".to_owned()),
            thumbnail_url: Some("https://i.imgur.com/shot_t.png".to_owned()),
            deletion_url: None,
            thumbnail_file: None,
            error: None,
            host: "Imgur".to_owned(),
            data_kind: DataKind::Image,
            started: chrono::Local::now(),
            progress: None,
            upload_cancel: None,
            downloading: false,
            upload_result: None,
            image_preview: None,
        };
        entry.deletion_url = None;
        let formats = create_after_upload_formats(
            &entry,
            &[ClipboardFormat::new("MD", "[img]($url)")],
            &|p| p == Path::new("/tmp/shot.png"),
        );
        assert!(formats.iter().any(|f| f.text == "https://i.imgur.com/shot.png"));
        assert!(formats.iter().any(|f| f.text == "[img]https://i.imgur.com/shot.png[/img]"));
        assert!(formats.iter().any(|f| f.text == "file:///tmp/shot.png"));
        assert!(formats.iter().any(|f| f.text == "[img](https://i.imgur.com/shot.png)"));
    }

    #[test]
    fn file_exist_info_rules_match_gpui() {
        let info = FileExistInfo::new(PathBuf::from("/tmp/capture.png"));
        assert!(info.can_use_new_name("renamed"));
        assert!(!info.can_use_new_name(""));
        assert!(!info.can_use_new_name("CAPTURE"));
        assert_eq!(info.new_file_name("renamed"), "renamed.png");
        assert_eq!(
            info.resolve(&FileExistAnswer::NewName("renamed".into()), |_| false),
            Some(PathBuf::from("/tmp/renamed.png"))
        );
        assert_eq!(info.resolve(&FileExistAnswer::Cancel, |_| false), None);
    }

    #[test]
    fn file_exist_window_names_the_file_of_a_question_opened_by_the_last_answer() {
        use nsh_core::geometry::{Points, Size};
        use nsh_engine::{EngineConfig, Root};
        use nsh_testing::Headless;

        crate::set_headless_for_tests(true);

        fn ask(store: AppStore, name: &str) {
            let mut task = TaskSettings::default();
            task.after_capture_job = AfterCaptureTasks::None;
            let pending = PendingCaptureSave {
                img: Arc::new(RgbaImage::new(4, 4)),
                prefix: "Test".to_owned(),
                task,
                copy: false,
            };
            let path = Path::new("/sharex-missing").join(name);
            open_file_exist_window(store, path, PendingSave::Capture(pending));
        }

        #[component]
        fn FileExistProbe() -> impl IntoElement {
            let store = AppStore::with_history(false);
            ask(store, "first.png");
            view()
                .flex_1()
                .child(button().child(text("answer and ask again")).on_press(move || {
                    complete_file_exist(store, FileExistAnswer::Cancel);
                    ask(store, "second.jpg");
                }))
                .child(file_exist_window(store))
        }

        let mut config = EngineConfig::new(Root::of::<FileExistProbe>());
        config.viewport = Size::new(Points(1280.0), Points(820.0));
        let mut app = Headless::start(config).unwrap();
        let full_path = |name: &str| Path::new("/sharex-missing").join(name).to_string_lossy().into_owned();

        app.wait_for(&full_path("first.png")).unwrap();
        app.press("text:answer and ask again").unwrap();
        // The window stays open for the second question, so every name must follow it.
        app.wait_for(&full_path("second.jpg")).unwrap();
        app.wait_for("text:second.jpg").unwrap();
        assert!(!app.shows("first.png"));
    }

    #[test]
    fn after_capture_window_radio_buttons_respond_and_apply_on_continue() {
        use nsh_core::geometry::{Points, Size};
        use nsh_engine::{EngineConfig, Root};
        use nsh_testing::Headless;

        crate::set_headless_for_tests(true);

        #[component]
        fn AfterCaptureProbe() -> impl IntoElement {
            let store = AppStore::with_history(false);
            let mut task = TaskSettings::default();
            task.after_capture_job = AfterCaptureTasks::CopyImageToClipboard;
            let img = RgbaImage::from_pixel(32, 24, image::Rgba([10, 20, 30, 255]));
            open_after_capture_window(store, img, "Test", task);
            view().flex_1().child(after_capture_window(store))
        }

        let mut config = EngineConfig::new(Root::of::<AfterCaptureProbe>());
        config.viewport = Size::new(Points(1280.0), Points(820.0));
        config.environment.os = nsh_core::platform::Os::Linux;
        let mut app = Headless::start(config).unwrap();

        app.wait_for(tr(m::AfterCaptureWindow_Heading)).unwrap();
        // Initial goal is CopyImage, so Destinations is hidden.
        assert!(!app.shows(tr(m::AfterCaptureWindow_Destinations)));

        // Clicking the "Copy URL" radio button must reactively show Destinations and the Upload required step.
        app.press(&format!("text:{}", tr(m::AfterCaptureWindow_GoalCopyUrlDescription)))
            .unwrap();
        app.wait_for(tr(m::AfterCaptureWindow_Destinations)).unwrap();
        app.wait_for(after_capture_task_description(AfterCaptureTasks::UploadImageToHost))
            .unwrap();

        // Clicking "Copy file path" must hide Destinations and switch Required steps.
        app.press(&format!(
            "text:{}",
            tr(m::AfterCaptureWindow_GoalCopyFilePathDescription)
        ))
        .unwrap();
        assert!(!app.shows(tr(m::AfterCaptureWindow_Destinations)));
        app.wait_for(after_capture_task_description(
            AfterCaptureTasks::CopyFilePathToClipboard,
        ))
        .unwrap();

        // Clicking "Copy image" keeps Destinations hidden and shows Copy image in Required steps.
        app.press(&format!(
            "text:{}",
            tr(m::AfterCaptureWindow_GoalCopyImageDescription)
        ))
        .unwrap();
        assert!(!app.shows(tr(m::AfterCaptureWindow_Destinations)));
        app.wait_for(after_capture_task_description(
            AfterCaptureTasks::CopyImageToClipboard,
        ))
        .unwrap();

        // Clicking Continue finishes with the live session and closes the window.
        app.press(&format!("role:button[{}]", tr(m::AfterCaptureWindow_Continue)))
            .unwrap();
        assert!(!app.shows(tr(m::AfterCaptureWindow_Heading)));
    }
}
