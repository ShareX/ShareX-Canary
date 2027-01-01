//! Upload confirmation dialogs, upload dialogs (Shorten URL, Upload URL, Text, Clipboard,
//! Folder upload, InputBox, OutputBox), and Drag-and-drop upload floating target (#2009).

#[allow(unused_imports)]
use crate::file_dialog_compat::{OpenDialog, SaveDialog, pick_paths, pick_save_path};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use image::RgbaImage;
use nsh_base::input;
use nsh_core::{
    desktop::{WindowAttributes, WindowKind, WindowLevel, WindowPosition},
    element::{
        AnyElement, ImageSrc,
        desktop::{MenuItem, popup_menu_at, window as app_window},
        scroll,
    },
    
    geometry::{px, size},
    prelude::*,
};
use sharex_core::{
    ContentAlignment,
    settings::{ApplicationConfig, TaskSettings},
};
use sharex_icons::app as i;
use sharex_l10n::{helpers as h, main as m, tr, uploaders as u};
use sharex_nsh_ui::{ActionVariant, card, check_item, icon};
use sharex_uploaders::{
    EmailPromptResult, InstancePickerPrompt, Interaction, YouTubeVideoOptions,
    config::YouTubeVideoPrivacy,
};

use crate::{
    flow_capture_upload::{
        accent_text_color, danger_color, flow_action_button, flow_header, preview_panel,
    },
    store::AppStore,
    store_settings::{headless, load_app_config, update_app_config},
};

// =============================================================================
// 1. Upload confirmation window (Multi-upload & Large file warning)
// =============================================================================

#[derive(Clone)]
pub enum ConfirmAction {
    UploadFiles(Vec<PathBuf>, TaskSettings),
    FinishLargeCapture {
        entry_id: u64,
        img: Arc<RgbaImage>,
        file_name: String,
        delete_after_path: Option<PathBuf>,
        task: TaskSettings,
    },
    UploadLargeFile(PathBuf, TaskSettings),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConfirmKind {
    MultiUpload(usize),
    LargeFile,
}

#[derive(Clone)]
pub struct UploadConfirmSession {
    pub kind: ConfirmKind,
    pub dont_show_again: bool,
    pub action: Option<ConfirmAction>,
}

pub fn large_file_limit(megabytes: i32, binary_units: bool) -> Option<u64> {
    let mb = u64::try_from(megabytes).ok().filter(|mb| *mb > 0)?;
    Some(if binary_units {
        mb * 1024 * 1024
    } else {
        mb * 1000 * 1000
    })
}

pub fn open_multi_upload_confirm(store: AppStore, files: Vec<PathBuf>, task: TaskSettings) {
    let count = files.len();
    store.flow.confirm_slot.set(Some(UploadConfirmSession {
        kind: ConfirmKind::MultiUpload(count),
        dont_show_again: false,
        action: Some(ConfirmAction::UploadFiles(files, task)),
    }));
    store.flow.confirm_rev.update(|n| *n += 1);
    store.flow.confirm_open.set(true);
    store
        .status_line
        .set(format!("Confirm uploading {count} files."));
}

pub fn open_large_file_confirm_file(store: AppStore, path: PathBuf, task: TaskSettings) {
    store.flow.confirm_slot.set(Some(UploadConfirmSession {
        kind: ConfirmKind::LargeFile,
        dont_show_again: false,
        action: Some(ConfirmAction::UploadLargeFile(path, task)),
    }));
    store.flow.confirm_rev.update(|n| *n += 1);
    store.flow.confirm_open.set(true);
    store
        .status_line
        .set("Confirm uploading large file.".to_owned());
}

pub fn open_large_file_confirm_capture(
    store: AppStore,
    entry_id: u64,
    img: Arc<RgbaImage>,
    file_name: String,
    delete_after_path: Option<PathBuf>,
    task: TaskSettings,
) {
    store.flow.confirm_slot.set(Some(UploadConfirmSession {
        kind: ConfirmKind::LargeFile,
        dont_show_again: false,
        action: Some(ConfirmAction::FinishLargeCapture {
            entry_id,
            img,
            file_name,
            delete_after_path,
            task,
        }),
    }));
    store.flow.confirm_rev.update(|n| *n += 1);
    store.flow.confirm_open.set(true);
    store
        .status_line
        .set("Confirm uploading large capture.".to_owned());
}

pub(super) fn finish_confirmation(store: AppStore, confirmed: bool) {
    let Some(session) = store.flow.confirm_slot.get_untracked() else {
        return;
    };
    store.flow.confirm_open.set(false);
    store.flow.confirm_slot.set(None);
    if session.dont_show_again && confirmed {
        match session.kind {
            ConfirmKind::MultiUpload(_) => {
                update_app_config(|c| c.show_multi_upload_warning = false);
            }
            ConfirmKind::LargeFile => {
                update_app_config(|c| c.show_large_file_size_warning = 0);
            }
        }
    }
    if !confirmed {
        store.status_line.set("Upload cancelled.".to_owned());
        return;
    }
    if let Some(action) = session.action {
        match action {
            ConfirmAction::UploadFiles(files, task) => {
                for p in files {
                    store.upload_file_path(p, task.clone());
                }
            }
            ConfirmAction::FinishLargeCapture {
                entry_id,
                img,
                file_name,
                delete_after_path,
                task,
            } => {
                store.dispatch_captured_image_upload(
                    entry_id,
                    (*img).clone(),
                    file_name,
                    delete_after_path,
                    task,
                );
            }
            ConfirmAction::UploadLargeFile(path, task) => {
                store.upload_file_path_skip_large_warning(path, task);
            }
        }
    }
}

pub fn upload_confirmation_window(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let flow = store.flow;
    let mut attrs = WindowAttributes::default();
    attrs.level = Some(WindowLevel::Floating);
    attrs.resizable = Some(false);
    app_window()
        .id("upload-confirmation")
        .title(move || {
            let _ = flow.confirm_rev.get();
            match flow.confirm_slot.with_untracked(|s| s.as_ref().map(|x| x.kind)) {
                Some(ConfirmKind::MultiUpload(_)) => {
                    tr(m::MultiUploadConfirmationWindow_Title).to_owned()
                }
                _ => tr(m::LargeFileUploadWarningWindow_Title).to_owned(),
            }
        })
        .default_size(size(px(460.0), px(230.0)))
        .default_position(WindowPosition::Center)
        .attributes(attrs)
        .open(move || flow.confirm_open.get())
        .on_close_press(move |_| finish_confirmation(store, false))
        .content(move || {
            let _ = flow.confirm_rev.get();
            let Some(session) = flow.confirm_slot.get_untracked() else {
                return view().flex_1();
            };
            let (icon_key, message, dont_label, confirm_label, cancel_label) = match session.kind
            {
                ConfirmKind::MultiUpload(count) => (
                    i::FILES,
                    tr(m::MultiUploadConfirmationWindow_Message)
                        .replace("{0}", &count.to_string()),
                    tr(m::MultiUploadConfirmationWindow_DontShowAgain),
                    tr(m::MultiUploadConfirmationWindow_Upload),
                    tr(m::MultiUploadConfirmationWindow_Cancel),
                ),
                ConfirmKind::LargeFile => (
                    i::WARNING,
                    tr(m::LargeFileUploadWarningWindow_Message).to_owned(),
                    tr(m::LargeFileUploadWarningWindow_DontShowAgain),
                    tr(m::LargeFileUploadWarningWindow_Continue),
                    tr(m::LargeFileUploadWarningWindow_Cancel),
                ),
            };
            let checked = session.dont_show_again;

            view()
                .flex_1()
                .p(px(18.0))
                .gap(px(14.0))
                .bg(move || t.bg_main())
                .text_color(move || t.text())
                .child(
                    card(t)
                        .flex_1()
                        .gap(px(10.0))
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap(px(12.0))
                                .child(
                                    view()
                                        .text_color(move || accent_text_color(t))
                                        .child(icon(icon_key, 28.0)),
                                )
                                .child(
                                    view()
                                        .flex_1()
                                        .child(text(message).text_size(px(14.0)).text_color(move || t.text())),
                                ),
                        )
                        .child(check_item(t, dont_label, move || checked, move || {
                            flow.confirm_slot.update(|slot| {
                                if let Some(s) = slot {
                                    s.dont_show_again = !s.dont_show_again;
                                }
                            });
                            flow.confirm_rev.update(|n| *n += 1);
                        })),
                )
                .child(
                    view()
                        .flex_row()
                        .justify_end()
                        .gap(px(8.0))
                        .child(flow_action_button(
                            t,
                            cancel_label,
                            ActionVariant::Secondary,
                            true,
                            move || finish_confirmation(store, false),
                        ))
                        .child(flow_action_button(
                            t,
                            confirm_label,
                            ActionVariant::Primary,
                            true,
                            move || finish_confirmation(store, true),
                        )),
                )
        })
}

// =============================================================================
// 2. Upload dialogs (Shorten URL, Upload URL, Text upload, Clipboard viewer)
// =============================================================================

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UploadDialogKind {
    ShortenUrl,
    UploadUrl,
    Text,
    Clipboard,
}

#[derive(Clone)]
pub enum ClipboardPreviewData {
    Image {
        rgba: Arc<RgbaImage>,
        preview: (ImageSrc, u32, u32),
    },
    Text(String),
    Files(Vec<PathBuf>),
    Empty,
}

#[derive(Clone)]
pub struct UploadDialogSession {
    pub kind: UploadDialogKind,
    pub task: TaskSettings,
    pub input_text: String,
    pub clipboard: ClipboardPreviewData,
    pub dont_show_again: bool,
}

pub fn is_supported_url(text: &str) -> bool {
    let text = text.trim();
    let Some((scheme, rest)) = text.split_once("://") else {
        return false;
    };
    if !["http", "https", "ftp"]
        .iter()
        .any(|s| scheme.eq_ignore_ascii_case(s))
    {
        return false;
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host_port = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let (host, port) = match host_port.strip_prefix('[') {
        Some(v6) => match v6.split_once(']') {
            Some((h, rem)) => (h, rem.strip_prefix(':').unwrap_or(rem)),
            None => return false,
        },
        None => host_port.split_once(':').unwrap_or((host_port, "")),
    };
    port.chars().all(|c| c.is_ascii_digit())
        && !host.is_empty()
        && !host.contains(char::is_whitespace)
        && !host.contains(['<', '>', '"', '\\', '^', '`', '{', '|', '}'])
}

fn read_clipboard_preview() -> ClipboardPreviewData {
    if headless() {
        return ClipboardPreviewData::Empty;
    }
    let Ok(mut cb) = arboard::Clipboard::new() else {
        return ClipboardPreviewData::Empty;
    };
    if let Ok(img) = cb.get_image()
        && let Some(rgba) =
            RgbaImage::from_raw(img.width as u32, img.height as u32, img.bytes.into_owned())
    {
        let w = rgba.width();
        let h = rgba.height();
        let src = ImageSrc::rgba(w, h, rgba.as_raw().clone());
        return ClipboardPreviewData::Image {
            rgba: Arc::new(rgba),
            preview: (src, w, h),
        };
    }
    if let Ok(txt) = cb.get_text()
        && !txt.is_empty()
    {
        return ClipboardPreviewData::Text(txt);
    }
    if let Ok(files) = cb.get().file_list()
        && !files.is_empty()
    {
        return ClipboardPreviewData::Files(files);
    }
    ClipboardPreviewData::Empty
}

fn read_clipboard_text_if_any() -> Option<String> {
    if headless() {
        return None;
    }
    arboard::Clipboard::new()
        .ok()?
        .get_text()
        .ok()
        .filter(|t| !t.is_empty())
}

pub fn open_shorten_url_dialog(store: AppStore, task: TaskSettings) {
    let initial = read_clipboard_text_if_any()
        .map(|s| s.trim().to_owned())
        .filter(|s| is_supported_url(s))
        .unwrap_or_default();
    store.active_flyout.set(None);
    store.flow.dialog_slot.set(Some(UploadDialogSession {
        kind: UploadDialogKind::ShortenUrl,
        task,
        input_text: initial.clone(),
        clipboard: ClipboardPreviewData::Empty,
        dont_show_again: false,
    }));
    store.flow.dialog_input.set(initial);
    store.flow.dialog_rev.update(|n| *n += 1);
    store.flow.dialog_open.set(true);
    store.status_line.set("Shorten URL dialog open.".to_owned());
}

pub fn open_url_upload_dialog(store: AppStore, task: TaskSettings) {
    let initial = read_clipboard_text_if_any()
        .map(|s| s.trim().to_owned())
        .filter(|s| is_supported_url(s))
        .unwrap_or_default();
    store.active_flyout.set(None);
    store.flow.dialog_slot.set(Some(UploadDialogSession {
        kind: UploadDialogKind::UploadUrl,
        task,
        input_text: initial.clone(),
        clipboard: ClipboardPreviewData::Empty,
        dont_show_again: false,
    }));
    store.flow.dialog_input.set(initial);
    store.flow.dialog_rev.update(|n| *n += 1);
    store.flow.dialog_open.set(true);
    store.status_line.set("URL upload dialog open.".to_owned());
}

pub fn open_text_upload_dialog(store: AppStore, task: TaskSettings, initial: Option<String>) {
    let text_val = initial.or_else(read_clipboard_text_if_any).unwrap_or_default();
    store.active_flyout.set(None);
    store.flow.dialog_slot.set(Some(UploadDialogSession {
        kind: UploadDialogKind::Text,
        task,
        input_text: text_val.clone(),
        clipboard: ClipboardPreviewData::Empty,
        dont_show_again: false,
    }));
    store.flow.dialog_input.set(text_val);
    store.flow.dialog_rev.update(|n| *n += 1);
    store.flow.dialog_open.set(true);
    store.status_line.set("Text upload dialog open.".to_owned());
}

pub fn open_clipboard_upload_dialog(store: AppStore, task: TaskSettings) {
    store.active_flyout.set(None);
    if !load_app_config().show_clipboard_content_viewer && !headless() {
        store.upload_clipboard_with_task(task);
        return;
    }
    let clipboard = read_clipboard_preview();
    open_clipboard_viewer_with_data(store, task, clipboard);
}

pub fn open_clipboard_viewer_with_data(
    store: AppStore,
    task: TaskSettings,
    clipboard: ClipboardPreviewData,
) {
    let input_text = match &clipboard {
        ClipboardPreviewData::Text(t) => t.clone(),
        _ => String::new(),
    };
    store.flow.dialog_slot.set(Some(UploadDialogSession {
        kind: UploadDialogKind::Clipboard,
        task,
        input_text: input_text.clone(),
        clipboard,
        dont_show_again: false,
    }));
    store.flow.dialog_input.set(input_text);
    store.flow.dialog_rev.update(|n| *n += 1);
    store.flow.dialog_open.set(true);
    store
        .status_line
        .set("Clipboard upload viewer open.".to_owned());
}

pub fn open_upload_folder_dialog(store: AppStore, task: TaskSettings) {
    store.active_flyout.set(None);
    if store.disable_upload.get_untracked() {
        store.status_line.set("Uploads are disabled.".to_owned());
        return;
    }
    if headless() {
        store
            .status_line
            .set(format!("Upload folder target: {}", task.file_destination));
        return;
    }
    let dialog = OpenDialog::folders().title(crate::store::upload_dialog_title(tr(m::UploadManager_UploadFolder_Folder_upload)));
    store.spawn_on_app_owner(async move {
        let Some(paths) = crate::store::pick_upload_paths(dialog).await else {
            return;
        };
        let Some(folder) = paths.into_iter().next() else {
            return;
        };
        store.upload_folder_path(folder, task);
    });
}

fn submit_upload_dialog(store: AppStore) {
    let Some(session) = store.flow.dialog_slot.get_untracked() else {
        return;
    };
    let live_input = store.flow.dialog_input.get_untracked();
    if session.dont_show_again && session.kind == UploadDialogKind::Clipboard {
        update_app_config(|c| c.show_clipboard_content_viewer = false);
    }
    store.flow.dialog_open.set(false);
    store.flow.dialog_slot.set(None);
    match session.kind {
        UploadDialogKind::ShortenUrl => {
            store.shorten_url_value(live_input.trim().to_owned(), session.task);
        }
        UploadDialogKind::UploadUrl => {
            store.upload_url_value(live_input.trim().to_owned(), session.task);
        }
        UploadDialogKind::Text => {
            store.upload_text_value(live_input, session.task);
        }
        UploadDialogKind::Clipboard => match session.clipboard {
            ClipboardPreviewData::Image { rgba, .. } => {
                store.record_captured_image_with_task(
                    (*rgba).clone(),
                    "Clipboard",
                    session.task,
                    false,
                );
            }
            ClipboardPreviewData::Text(txt) => {
                if !store.upload_clipboard_url_action(&txt, &session.task)
                    && !store.upload_clipboard_folder_index_action(&txt, &session.task)
                {
                    store.upload_text_value(txt, session.task);
                }
            }
            ClipboardPreviewData::Files(files) => {
                store.upload_files_batch(files, session.task);
            }
            ClipboardPreviewData::Empty => {}
        },
    }
}

pub fn upload_dialogs_window(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let flow = store.flow;
    let mut attrs = WindowAttributes::default();
    attrs.level = Some(WindowLevel::Floating);
    app_window()
        .id("upload-dialog")
        .title(move || {
            let _ = flow.dialog_rev.get();
            match flow.dialog_slot.with_untracked(|s| s.as_ref().map(|x| x.kind)) {
                Some(UploadDialogKind::ShortenUrl) => tr(m::ShortenURLWindow_Title).to_owned(),
                Some(UploadDialogKind::UploadUrl) => tr(m::URLUploadWindow_Title).to_owned(),
                Some(UploadDialogKind::Text) => {
                    tr(u::TextUploadWindow_ShareX_Text_upload).to_owned()
                }
                Some(UploadDialogKind::Clipboard) => {
                    format!("ShareX - {}", tr(m::ClipboardUploadWindow_ClipboardUpload))
                }
                None => tr(m::URLUploadWindow_Title).to_owned(),
            }
        })
        .default_size(size(px(620.0), px(440.0)))
        .default_position(WindowPosition::Center)
        .attributes(attrs)
        .open(move || flow.dialog_open.get())
        .on_close_press(move |_| {
            flow.dialog_open.set(false);
            flow.dialog_slot.set(None);
        })
        .content(move || {
            let _ = flow.dialog_rev.get();
            let Some(session) = flow.dialog_slot.get_untracked() else {
                return view().flex_1();
            };

            let kind_now = session.kind;
            let clip_ready = !matches!(session.clipboard, ClipboardPreviewData::Empty);
            let (icon_key, heading, subtitle, cancel_label, action_label) = match &session.kind {
                UploadDialogKind::ShortenUrl => (
                    i::SHORT_LINK,
                    tr(m::ShortenURLWindow_Heading).to_owned(),
                    None,
                    tr(m::ShortenURLWindow_Cancel),
                    tr(m::ShortenURLWindow_Shorten),
                ),
                UploadDialogKind::UploadUrl => (
                    i::LINK,
                    tr(m::URLUploadWindow_Heading).to_owned(),
                    Some(SharedString::from(tr(m::URLUploadWindow_Prompt))),
                    tr(m::URLUploadWindow_Cancel),
                    tr(m::URLUploadWindow_Upload),
                ),
                UploadDialogKind::Text => (
                    i::FILE_TEXT,
                    tr(u::TextUploadWindow_Text_upload).to_owned(),
                    Some(SharedString::from(tr(
                        u::TextUploadWindow_Enter_or_paste_the_text_you_want_to_upload,
                    ))),
                    tr(u::TextUploadWindow_Cancel),
                    tr(u::TextUploadWindow_Upload),
                ),
                UploadDialogKind::Clipboard => {
                    let sub = match &session.clipboard {
                        ClipboardPreviewData::Image { preview: (_, w, h), .. } => {
                            tr(m::ClipboardUploadWindow_ImageSummary)
                                .replace("{0}", &w.to_string())
                                .replace("{1}", &h.to_string())
                        }
                        ClipboardPreviewData::Text(txt) => tr(m::ClipboardUploadWindow_TextSummary)
                            .replace("{0}", &txt.chars().count().to_string()),
                        ClipboardPreviewData::Files(files) => {
                            tr(m::ClipboardUploadWindow_FileSummary)
                                .replace("{0}", &files.len().to_string())
                        }
                        ClipboardPreviewData::Empty => tr(m::ClipboardUploadWindow_Empty).to_owned(),
                    };
                    (
                        i::UPLOAD_CLIPBOARD,
                        tr(m::ClipboardUploadWindow_ClipboardUpload).to_owned(),
                        Some(SharedString::from(sub)),
                        tr(m::ClipboardUploadWindow_Cancel),
                        tr(m::ClipboardUploadWindow_Upload),
                    )
                }
            };

            let can_submit = move || match kind_now {
                UploadDialogKind::ShortenUrl | UploadDialogKind::UploadUrl => {
                    is_supported_url(&flow.dialog_input.get())
                }
                UploadDialogKind::Text => !flow.dialog_input.get().is_empty(),
                UploadDialogKind::Clipboard => clip_ready,
            };
            let show_validation = move || {
                let val = flow.dialog_input.get();
                matches!(
                    kind_now,
                    UploadDialogKind::ShortenUrl | UploadDialogKind::UploadUrl
                ) && !val.trim().is_empty()
                    && !is_supported_url(&val)
            };
            let validation_text = if session.kind == UploadDialogKind::ShortenUrl {
                tr(m::ShortenURLWindow_Validation)
            } else {
                tr(m::URLUploadWindow_Validation)
            };

            let body: AnyElement = match &session.kind {
                UploadDialogKind::ShortenUrl | UploadDialogKind::UploadUrl => {
                    let placeholder = if session.kind == UploadDialogKind::ShortenUrl {
                        tr(m::ShortenURLWindow_URL)
                    } else {
                        tr(m::URLUploadWindow_URL)
                    };
                    card(t)
                        .gap(px(8.0))
                        .child(
                            input()
                                .placeholder(placeholder)
                                .value(move || flow.dialog_input.get())
                                .on_change(move |v: &str| {
                                    flow.dialog_input.set(v.to_owned());
                                })
                                .h(px(36.0))
                                .px(px(10.0))
                                .rounded(px(4.0))
                                .bg(move || t.control_bg())
                                .border_1()
                                .border_color(move || t.control_border())
                                .text_color(move || t.text()),
                        )
                        .child(when(show_validation, move || {
                            text(validation_text)
                                .text_size(px(12.0))
                                .text_color(move || danger_color(t))
                        }))
                        .into_element()
                }
                UploadDialogKind::Text => card(t)
                    .flex_1()
                    .child(
                        input()
                            .multiline(true)
                            .value(move || flow.dialog_input.get())
                            .on_change(move |v: &str| {
                                flow.dialog_input.set(v.to_owned());
                            })
                            .flex_1()
                            .p_2()
                            .rounded(px(4.0))
                            .bg(move || t.control_bg())
                            .border_1()
                            .border_color(move || t.control_border())
                            .text_color(move || t.text()),
                    )
                    .into_element(),
                UploadDialogKind::Clipboard => match &session.clipboard {
                    ClipboardPreviewData::Image { rgba, preview } => preview_panel(
                        t,
                        Some(preview.clone()),
                        Some(rgba.clone()),
                        None,
                        tr(m::ClipboardUploadWindow_Empty),
                        tr(m::AfterCaptureWindow_CopyPreviewImage),
                        store,
                    )
                    .into_element(),
                    ClipboardPreviewData::Text(txt) => {
                        let txt_val = txt.clone();
                        card(t)
                            .flex_1()
                            .child(
                                input()
                                    .test_id("clipboard-upload-text-preview")
                                    .multiline(true)
                                    .readonly(true)
                                    .focusable(true)
                                    .value(move || txt_val.clone())
                                    .flex_1()
                                    .p_2()
                                    .rounded(px(4.0))
                                    .bg(move || t.control_bg())
                                    .border_1()
                                    .border_color(move || t.control_border())
                                    .text_color(move || t.text()),
                            )
                            .into_element()
                    }
                    ClipboardPreviewData::Files(files) => {
                        let mut col = view().gap(px(4.0));
                        for f in files {
                            col = col.child(
                                text(f.to_string_lossy().into_owned())
                                    .text_size(px(12.0))
                                    .text_color(move || t.text()),
                            );
                        }
                        card(t)
                            .flex_1()
                            .child(scroll().flex_1().child(col))
                            .into_element()
                    }
                    ClipboardPreviewData::Empty => card(t)
                        .flex_1()
                        .items_center()
                        .justify_center()
                        .child(
                            text(tr(m::ClipboardUploadWindow_Empty))
                                .text_size(px(13.0))
                                .text_color(move || t.text_secondary()),
                        )
                        .into_element(),
                },
            };

            let footer_left: AnyElement = match session.kind {
                UploadDialogKind::Text => text(move || {
                    let count = flow.dialog_input.get().encode_utf16().count();
                    let fmt = if count == 1 {
                        tr(u::TextUploadWindow_Character_count_singular)
                    } else {
                        tr(u::TextUploadWindow_Character_count_plural)
                    };
                    fmt.replace("{0:N0}", &sharex_core::locale::number(count as i64))
                })
                .text_size(px(12.0))
                .text_color(move || t.text_secondary())
                .into_element(),
                UploadDialogKind::Clipboard => {
                    let checked = session.dont_show_again;
                    check_item(
                        t,
                        tr(m::ClipboardUploadWindow_DontShowAgain),
                        move || checked,
                        move || {
                            flow.dialog_slot.update(|slot| {
                                if let Some(s) = slot {
                                    s.dont_show_again = !s.dont_show_again;
                                }
                            });
                            flow.dialog_rev.update(|n| *n += 1);
                        },
                    )
                    .into_element()
                }
                _ => view().into_element(),
            };

            let submit = move || {
                if flow.dialog_open.get_untracked() && can_submit() {
                    submit_upload_dialog(store);
                }
            };
            let cancel = move || {
                flow.dialog_open.set(false);
                flow.dialog_slot.set(None);
            };
            if kind_now == UploadDialogKind::Clipboard {
                // The clipboard viewer is a confirmation, not a text editor.
                // Keep Enter available even when its text preview has focus.
                let options = nsh_core::element::KeyOptions {
                    when: nsh_core::keymap::When::Always,
                    ..Default::default()
                };
                nsh_core::element::on_key_with("enter", options, move |_| submit());
                nsh_core::element::on_key_with("escape", options, move |_| cancel());
            }

            view()
                .flex_1()
                .bg(move || t.bg_main())
                .text_color(move || t.text())
                .child(flow_header(t, icon_key, heading, subtitle, None))
                .child(view().flex_1().p(px(16.0)).gap(px(12.0)).child(body))
                .child(
                    view()
                        .px(px(16.0))
                        .pb(px(16.0))
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(view().flex_1().child(footer_left))
                        .child(
                            view()
                                .flex_row()
                                .gap(px(8.0))
                                .child(flow_action_button(
                                    t,
                                    cancel_label,
                                    ActionVariant::Secondary,
                                    true,
                                    cancel,
                                ))
                                .child(
                                    nsh_base::button()
                                        .disabled(move || !can_submit())
                                        .on_press(submit)
                                        .flex_row()
                                        .items_center()
                                        .justify_center()
                                        .gap_2()
                                        .h(px(32.0))
                                        .px_3()
                                        .rounded(px(4.0))
                                        .bg(move || t.accent())
                                        .border_1()
                                        .border_color(move || t.accent_border())
                                        .active(|s| s.opacity(0.78))
                                        .disabled_style(|s| s.opacity(0.45))
                                        .child(
                                            text(action_label)
                                                .text_size(px(13.0))
                                                .text_color(move || t.accent_fg()),
                                        ),
                                ),
                        ),
                )
        })
}

// =============================================================================
// 3. Interactive uploader prompts (InputBox, OutputBox, Select, Email, YouTube, PickInstance)
// =============================================================================

#[allow(dead_code)]
pub enum PromptOutcome<T> {
    Resolved(T),
    Unavailable,
}

type ReplySlot<T> = Arc<Mutex<Option<mpsc::SyncSender<PromptOutcome<T>>>>>;

fn make_reply_slot<T>(tx: mpsc::SyncSender<PromptOutcome<T>>) -> ReplySlot<T> {
    Arc::new(Mutex::new(Some(tx)))
}

fn send_reply<T>(slot: &ReplySlot<T>, outcome: PromptOutcome<T>) {
    if let Ok(mut guard) = slot.lock()
        && let Some(tx) = guard.take()
    {
        let _ = tx.send(outcome);
    }
}

pub enum PromptRequest {
    InputBox {
        title: String,
        default: String,
        reply: mpsc::SyncSender<PromptOutcome<Option<String>>>,
    },
    Select {
        values: Vec<String>,
        reply: mpsc::SyncSender<PromptOutcome<Option<String>>>,
    },
    OutputBox {
        title: String,
        text: String,
        reply: mpsc::SyncSender<PromptOutcome<()>>,
    },
    Email {
        to_email: String,
        subject: String,
        body: String,
        reply: mpsc::SyncSender<PromptOutcome<Option<EmailPromptResult>>>,
    },
    YouTube {
        options: YouTubeVideoOptions,
        reply: mpsc::SyncSender<PromptOutcome<Option<YouTubeVideoOptions>>>,
    },
    PickInstance {
        prompt: InstancePickerPrompt,
        reply: mpsc::SyncSender<PromptOutcome<Option<String>>>,
    },
}

/// Bridges background uploader worker threads to NSH's reactive prompt window.
#[derive(Clone)]
pub struct NshInteraction {
    sender: Option<Arc<mpsc::SyncSender<PromptRequest>>>,
}

impl NshInteraction {
    pub fn new(sender: Option<Arc<mpsc::SyncSender<PromptRequest>>>) -> Self {
        Self { sender }
    }

    #[cfg(test)]
    pub fn headless() -> Self {
        Self { sender: None }
    }
}

pub fn youtube_visibility_label(v: YouTubeVideoPrivacy) -> &'static str {
    match v {
        YouTubeVideoPrivacy::Public => tr(u::YouTubeVideoPrivacy_Public),
        YouTubeVideoPrivacy::Unlisted => tr(u::YouTubeVideoPrivacy_Unlisted),
        YouTubeVideoPrivacy::Private => tr(u::YouTubeVideoPrivacy_Private),
    }
}

impl Interaction for NshInteraction {
    fn input_box(&self, title: &str, default: &str) -> Option<String> {
        let Some(sender) = &self.sender else {
            return Some(default.to_owned());
        };
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        let req = PromptRequest::InputBox {
            title: title.to_owned(),
            default: default.to_owned(),
            reply: reply_tx,
        };
        if sender.try_send(req).is_err() {
            return Some(default.to_owned());
        }
        match reply_rx.recv() {
            Ok(PromptOutcome::Resolved(value)) => value,
            Ok(PromptOutcome::Unavailable) | Err(_) => Some(default.to_owned()),
        }
    }

    fn select(&self, values: &[String]) -> Option<String> {
        let filtered: Vec<String> = values
            .iter()
            .map(|v| v.trim().to_owned())
            .filter(|v| !v.is_empty())
            .collect();
        if filtered.is_empty() {
            return None;
        }
        let Some(sender) = &self.sender else {
            return filtered.first().cloned();
        };
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        let req = PromptRequest::Select {
            values: filtered.clone(),
            reply: reply_tx,
        };
        if sender.try_send(req).is_err() {
            return filtered.first().cloned();
        }
        match reply_rx.recv() {
            Ok(PromptOutcome::Resolved(value)) => value,
            Ok(PromptOutcome::Unavailable) | Err(_) => filtered.first().cloned(),
        }
    }

    fn output_box(&self, title: &str, text: &str) {
        if text.is_empty() {
            return;
        }
        let Some(sender) = &self.sender else {
            return;
        };
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        let req = PromptRequest::OutputBox {
            title: title.to_owned(),
            text: text.to_owned(),
            reply: reply_tx,
        };
        if sender.try_send(req).is_ok() {
            let _ = reply_rx.recv();
        }
    }

    fn email_dialog(&self, to_email: &str, subject: &str, body: &str) -> Option<EmailPromptResult> {
        let sender = self.sender.as_ref()?;
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        let req = PromptRequest::Email {
            to_email: to_email.to_owned(),
            subject: subject.to_owned(),
            body: body.to_owned(),
            reply: reply_tx,
        };
        if sender.try_send(req).is_err() {
            return None;
        }
        match reply_rx.recv() {
            Ok(PromptOutcome::Resolved(value)) => value,
            Ok(PromptOutcome::Unavailable) | Err(_) => None,
        }
    }

    fn pick_instance(&self, prompt: &InstancePickerPrompt) -> Option<String> {
        if prompt.compatible_instances.is_empty() {
            return None;
        }
        let sender = self.sender.as_ref()?;
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        let req = PromptRequest::PickInstance {
            prompt: prompt.clone(),
            reply: reply_tx,
        };
        if sender.try_send(req).is_err() {
            return None;
        }
        match reply_rx.recv() {
            Ok(PromptOutcome::Resolved(value)) => value,
            Ok(PromptOutcome::Unavailable) | Err(_) => None,
        }
    }

    fn youtube_video_options(&self, options: &YouTubeVideoOptions) -> Option<YouTubeVideoOptions> {
        let Some(sender) = &self.sender else {
            return Some(options.clone());
        };
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        let req = PromptRequest::YouTube {
            options: options.clone(),
            reply: reply_tx,
        };
        if sender.try_send(req).is_err() {
            return Some(options.clone());
        }
        match reply_rx.recv() {
            Ok(PromptOutcome::Resolved(value)) => value,
            Ok(PromptOutcome::Unavailable) | Err(_) => Some(options.clone()),
        }
    }
}

/// Installs the reactive upload-prompt pump so background uploaders can open modal dialogs.
pub(crate) fn install_upload_prompts(store: AppStore) {
    let (tx, rx) = mpsc::sync_channel::<PromptRequest>(16);
    store.flow.prompt_tx.set(Some(Arc::new(tx)));
    spawn(async move {
        loop {
            timer(Duration::from_millis(25)).await;
            if store.flow.prompt_open.get_untracked() {
                continue;
            }
            match rx.try_recv() {
                Ok(req) => open_prompt_request(store, req),
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => break,
            }
        }
    });
}

#[derive(Clone)]
pub enum PromptSession {
    InputBox {
        title: String,
        value: Signal<String>,
        ok_label: String,
        cancel_label: String,
        on_submit: Option<Arc<dyn Fn(Option<String>) + Send + Sync>>,
        reply: Option<ReplySlot<Option<String>>>,
    },
    OutputBox {
        title: String,
        text: String,
        reply: Option<ReplySlot<()>>,
    },
    Select {
        values: Vec<String>,
        reply: ReplySlot<Option<String>>,
    },
    Email {
        to_email: Signal<String>,
        subject: Signal<String>,
        body: Signal<String>,
        reply: ReplySlot<Option<EmailPromptResult>>,
    },
    YouTube {
        title: Signal<String>,
        description: Signal<String>,
        visibility: Signal<YouTubeVideoPrivacy>,
        reply: ReplySlot<Option<YouTubeVideoOptions>>,
    },
    PickInstance {
        prompt: InstancePickerPrompt,
        selected: Signal<Option<String>>,
        reply: ReplySlot<Option<String>>,
    },
}

fn dismiss_prompt_session(session: &PromptSession) {
    match session {
        PromptSession::InputBox {
            on_submit, reply, ..
        } => {
            if let Some(cb) = on_submit {
                cb(None);
            }
            if let Some(slot) = reply {
                send_reply(slot, PromptOutcome::Resolved(None));
            }
        }
        PromptSession::OutputBox { reply, .. } => {
            if let Some(slot) = reply {
                send_reply(slot, PromptOutcome::Resolved(()));
            }
        }
        PromptSession::Select { reply, .. } => {
            send_reply(reply, PromptOutcome::Resolved(None));
        }
        PromptSession::Email { reply, .. } => {
            send_reply(reply, PromptOutcome::Resolved(None));
        }
        PromptSession::YouTube { reply, .. } => {
            send_reply(reply, PromptOutcome::Resolved(None));
        }
        PromptSession::PickInstance { reply, .. } => {
            send_reply(reply, PromptOutcome::Resolved(None));
        }
    }
}

pub fn open_prompt_request(store: AppStore, req: PromptRequest) {
    let session = match req {
        PromptRequest::InputBox {
            title,
            default,
            reply,
        } => PromptSession::InputBox {
            title,
            value: signal(default),
            ok_label: tr(u::YouTubeVideoOptionsWindow_OK).to_owned(),
            cancel_label: tr(u::YouTubeVideoOptionsWindow_Cancel).to_owned(),
            on_submit: None,
            reply: Some(make_reply_slot(reply)),
        },
        PromptRequest::Select { values, reply } => PromptSession::Select {
            values,
            reply: make_reply_slot(reply),
        },
        PromptRequest::OutputBox { title, text, reply } => PromptSession::OutputBox {
            title,
            text,
            reply: Some(make_reply_slot(reply)),
        },
        PromptRequest::Email {
            to_email,
            subject,
            body,
            reply,
        } => PromptSession::Email {
            to_email: signal(to_email),
            subject: signal(subject),
            body: signal(body),
            reply: make_reply_slot(reply),
        },
        PromptRequest::YouTube { options, reply } => PromptSession::YouTube {
            title: signal(options.title),
            description: signal(options.description),
            visibility: signal(options.visibility),
            reply: make_reply_slot(reply),
        },
        PromptRequest::PickInstance { prompt, reply } => {
            let first_id = prompt.compatible_instances.first().map(|i| i.id.clone());
            PromptSession::PickInstance {
                prompt,
                selected: signal(first_id),
                reply: make_reply_slot(reply),
            }
        }
    };
    store.flow.prompt_slot.set(Some(session));
    store.flow.prompt_rev.update(|n| *n += 1);
    store.flow.prompt_open.set(true);
}

#[allow(dead_code)]
pub fn open_input_box(
    store: AppStore,
    title: String,
    default: String,
    ok_label: Option<&str>,
    cancel_label: Option<&str>,
    on_submit: impl Fn(Option<String>) + Send + Sync + 'static,
) {
    store.flow.prompt_slot.set(Some(PromptSession::InputBox {
        title,
        value: signal(default),
        ok_label: ok_label
            .unwrap_or(tr(u::YouTubeVideoOptionsWindow_OK))
            .to_owned(),
        cancel_label: cancel_label
            .unwrap_or(tr(u::YouTubeVideoOptionsWindow_Cancel))
            .to_owned(),
        on_submit: Some(Arc::new(on_submit)),
        reply: None,
    }));
    store.flow.prompt_rev.update(|n| *n += 1);
    store.flow.prompt_open.set(true);
}

#[allow(dead_code)]
pub fn open_output_box(store: AppStore, title: String, text: String) {
    store.flow.prompt_slot.set(Some(PromptSession::OutputBox {
        title,
        text,
        reply: None,
    }));
    store.flow.prompt_rev.update(|n| *n += 1);
    store.flow.prompt_open.set(true);
}

pub fn prompt_box_window(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let flow = store.flow;
    let mut attrs = WindowAttributes::default();
    attrs.level = Some(WindowLevel::Floating);
    app_window()
        .id("prompt-box")
        .title(move || {
            let _ = flow.prompt_rev.get();
            match flow.prompt_slot.get_untracked() {
                Some(PromptSession::InputBox { title, .. }) => {
                    let display = if title.trim().is_empty() {
                        tr(h::InputBoxWindow_Default_title).to_owned()
                    } else {
                        title
                    };
                    tr(h::InputBoxWindow_Title).replace("{0}", &display)
                }
                Some(PromptSession::OutputBox { title, .. }) => {
                    let display = if title.trim().is_empty() {
                        tr(h::OutputBoxWindow_Default_title).to_owned()
                    } else {
                        title
                    };
                    tr(h::OutputBoxWindow_Title).replace("{0}", &display)
                }
                Some(PromptSession::Select { .. }) => {
                    tr(u::ParserSelectWindow_ShareX_Select).to_owned()
                }
                Some(PromptSession::Email { .. }) => {
                    tr(u::EmailWindow_ShareX_Send_email).to_owned()
                }
                Some(PromptSession::YouTube { .. }) => {
                    tr(u::YouTubeVideoOptionsWindow_ShareX_YouTube_video_options).to_owned()
                }
                Some(PromptSession::PickInstance { .. }) => {
                    tr(m::InstancePickerWindow_ChooseDestination).to_owned()
                }
                None => tr(h::InputBoxWindow_Default_title).to_owned(),
            }
        })
        .default_size(size(px(600.0), px(460.0)))
        .default_position(WindowPosition::Center)
        .attributes(attrs)
        .open(move || flow.prompt_open.get())
        .on_close_press(move |_| {
            if let Some(session) = flow.prompt_slot.get_untracked() {
                dismiss_prompt_session(&session);
            }
            flow.prompt_open.set(false);
            flow.prompt_slot.set(None);
        })
        .content(move || {
            let _ = flow.prompt_rev.get();
            match flow.prompt_slot.get_untracked() {
                Some(PromptSession::InputBox {
                    value,
                    ok_label,
                    cancel_label,
                    on_submit,
                    reply,
                    ..
                }) => {
                    let cb_ok = on_submit.clone();
                    let cb_cancel = on_submit;
                    let reply_ok = reply.clone();
                    let reply_cancel = reply;
                    view()
                        .flex_1()
                        .p(px(16.0))
                        .gap(px(12.0))
                        .bg(move || t.bg_main())
                        .text_color(move || t.text())
                        .child(
                            input()
                                .value(move || value.get())
                                .on_change(move |v: &str| value.set(v.to_owned()))
                                .h(px(36.0))
                                .px(px(10.0))
                                .rounded(px(4.0))
                                .bg(move || t.control_bg())
                                .border_1()
                                .border_color(move || t.control_border())
                                .text_color(move || t.text()),
                        )
                        .child(
                            view()
                                .flex_row()
                                .justify_end()
                                .gap(px(8.0))
                                .child(flow_action_button(
                                    t,
                                    cancel_label,
                                    ActionVariant::Secondary,
                                    true,
                                    move || {
                                        if let Some(ref cb) = cb_cancel {
                                            cb(None);
                                        }
                                        if let Some(ref slot) = reply_cancel {
                                            send_reply(slot, PromptOutcome::Resolved(None));
                                        }
                                        flow.prompt_open.set(false);
                                        flow.prompt_slot.set(None);
                                    },
                                ))
                                .child(flow_action_button(
                                    t,
                                    ok_label,
                                    ActionVariant::Primary,
                                    true,
                                    move || {
                                        let submitted = value.get_untracked();
                                        if let Some(ref cb) = cb_ok {
                                            cb(Some(submitted.clone()));
                                        }
                                        if let Some(ref slot) = reply_ok {
                                            send_reply(
                                                slot,
                                                PromptOutcome::Resolved(Some(submitted)),
                                            );
                                        }
                                        flow.prompt_open.set(false);
                                        flow.prompt_slot.set(None);
                                    },
                                )),
                        )
                        .into_element()
                }
                Some(PromptSession::OutputBox {
                    text: body_text,
                    reply,
                    ..
                }) => {
                    let body_copy = body_text.clone();
                    view()
                        .flex_1()
                        .p(px(16.0))
                        .gap(px(12.0))
                        .bg(move || t.bg_main())
                        .text_color(move || t.text())
                        .child(
                            card(t).flex_1().child(
                                input()
                                    .multiline(true)
                                    .value(move || body_text.clone())
                                    .on_change(|_: &str| {})
                                    .flex_1()
                                    .p_2()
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
                                    tr(h::OutputBoxWindow_Copy_all),
                                    ActionVariant::Secondary,
                                    true,
                                    move || {
                                        if !headless() {
                                            let _ = sharex_core::clipboard::copy_text(&body_copy);
                                        }
                                        store.status_line.set("Copied output text.".to_owned());
                                    },
                                ))
                                .child(flow_action_button(
                                    t,
                                    tr(h::OutputBoxWindow_Close),
                                    ActionVariant::Primary,
                                    true,
                                    move || {
                                        if let Some(ref slot) = reply {
                                            send_reply(slot, PromptOutcome::Resolved(()));
                                        }
                                        flow.prompt_open.set(false);
                                        flow.prompt_slot.set(None);
                                    },
                                )),
                        )
                        .into_element()
                }
                Some(PromptSession::Select { values, reply }) => {
                    let mut list = view().flex_1().gap(px(8.0));
                    for val in values {
                        let chosen = val.clone();
                        let slot = reply.clone();
                        list = list.child(flow_action_button(
                            t,
                            val,
                            ActionVariant::Secondary,
                            true,
                            move || {
                                send_reply(&slot, PromptOutcome::Resolved(Some(chosen.clone())));
                                flow.prompt_open.set(false);
                                flow.prompt_slot.set(None);
                            },
                        ));
                    }
                    view()
                        .flex_1()
                        .p(px(16.0))
                        .gap(px(12.0))
                        .bg(move || t.bg_main())
                        .text_color(move || t.text())
                        .child(scroll().flex_1().child(list))
                        .into_element()
                }
                Some(PromptSession::Email {
                    to_email,
                    subject,
                    body,
                    reply,
                }) => {
                    let reply_send = reply.clone();
                    let reply_cancel = reply;
                    view()
                        .flex_1()
                        .p(px(16.0))
                        .gap(px(12.0))
                        .bg(move || t.bg_main())
                        .text_color(move || t.text())
                        .child(
                            card(t)
                                .flex_1()
                                .p(px(16.0))
                                .gap(px(12.0))
                                .child(
                                    view()
                                        .gap(px(5.0))
                                        .child(
                                            text(tr(u::EmailWindow_To_email))
                                                .text_size(px(13.0))
                                                .font_weight(FontWeight::SEMIBOLD),
                                        )
                                        .child(
                                            input()
                                                .value(move || to_email.get())
                                                .on_change(move |v: &str| to_email.set(v.to_owned()))
                                                .placeholder(
                                                    tr(u::EmailWindow_name_example_com).to_owned(),
                                                )
                                                .h(px(34.0))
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
                                        .gap(px(5.0))
                                        .child(
                                            text(tr(u::EmailWindow_Subject))
                                                .text_size(px(13.0))
                                                .font_weight(FontWeight::SEMIBOLD),
                                        )
                                        .child(
                                            input()
                                                .value(move || subject.get())
                                                .on_change(move |v: &str| subject.set(v.to_owned()))
                                                .placeholder(
                                                    tr(u::EmailWindow_Email_subject).to_owned(),
                                                )
                                                .h(px(34.0))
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
                                        .flex_1()
                                        .gap(px(5.0))
                                        .child(
                                            text(tr(u::EmailWindow_Message))
                                                .text_size(px(13.0))
                                                .font_weight(FontWeight::SEMIBOLD),
                                        )
                                        .child(
                                            input()
                                                .multiline(true)
                                                .value(move || body.get())
                                                .on_change(move |v: &str| body.set(v.to_owned()))
                                                .flex_1()
                                                .p_2()
                                                .rounded(px(4.0))
                                                .bg(move || t.control_bg())
                                                .border_1()
                                                .border_color(move || t.control_border())
                                                .text_color(move || t.text()),
                                        ),
                                ),
                        )
                        .child(
                            view()
                                .flex_row()
                                .justify_end()
                                .gap(px(8.0))
                                .child(flow_action_button(
                                    t,
                                    tr(u::EmailWindow_Send),
                                    ActionVariant::Primary,
                                    true,
                                    move || {
                                        let to = to_email.get_untracked();
                                        let subj = subject.get_untracked();
                                        let msg = body.get_untracked();
                                        let mut cfg = crate::uploaders_views::load_uploaders_config();
                                        if cfg.email_remember_last_to {
                                            cfg.email_last_to = to.clone();
                                            crate::uploaders_views::save_uploaders_config(&cfg);
                                        }
                                        send_reply(
                                            &reply_send,
                                            PromptOutcome::Resolved(Some(EmailPromptResult {
                                                to_email: to,
                                                subject: subj,
                                                body: msg,
                                            })),
                                        );
                                        flow.prompt_open.set(false);
                                        flow.prompt_slot.set(None);
                                    },
                                ))
                                .child(flow_action_button(
                                    t,
                                    tr(u::EmailWindow_Cancel),
                                    ActionVariant::Secondary,
                                    true,
                                    move || {
                                        send_reply(&reply_cancel, PromptOutcome::Resolved(None));
                                        flow.prompt_open.set(false);
                                        flow.prompt_slot.set(None);
                                    },
                                )),
                        )
                        .into_element()
                }
                Some(PromptSession::YouTube {
                    title,
                    description,
                    visibility,
                    reply,
                }) => {
                    let reply_ok = reply.clone();
                    let reply_cancel = reply;
                    let mut vis_row = view().flex_row().flex_wrap().gap(px(8.0));
                    for &v in YouTubeVideoPrivacy::ALL {
                        let label = youtube_visibility_label(v);
                        vis_row = vis_row.child(
                            nsh_base::button()
                                .on_press(move || visibility.set(v))
                                .h(px(30.0))
                                .px_3()
                                .rounded(px(4.0))
                                .border_1()
                                .bg(move || {
                                    if visibility.get() == v {
                                        t.accent()
                                    } else {
                                        t.control_bg()
                                    }
                                })
                                .border_color(move || {
                                    if visibility.get() == v {
                                        t.accent_border()
                                    } else {
                                        t.control_border()
                                    }
                                })
                                .child(
                                    text(label).text_size(px(13.0)).text_color(move || {
                                        if visibility.get() == v {
                                            t.accent_fg()
                                        } else {
                                            t.text()
                                        }
                                    }),
                                ),
                        );
                    }
                    view()
                        .flex_1()
                        .p(px(16.0))
                        .gap(px(12.0))
                        .bg(move || t.bg_main())
                        .text_color(move || t.text())
                        .child(
                            card(t)
                                .flex_1()
                                .p(px(16.0))
                                .gap(px(12.0))
                                .child(
                                    view()
                                        .gap(px(5.0))
                                        .child(
                                            text(tr(u::YouTubeVideoOptionsWindow_Title))
                                                .text_size(px(13.0))
                                                .font_weight(FontWeight::SEMIBOLD),
                                        )
                                        .child(
                                            input()
                                                .value(move || title.get())
                                                .on_change(move |v: &str| title.set(v.to_owned()))
                                                .placeholder(
                                                    tr(u::YouTubeVideoOptionsWindow_Video_title)
                                                        .to_owned(),
                                                )
                                                .h(px(34.0))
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
                                        .flex_1()
                                        .gap(px(5.0))
                                        .child(
                                            text(tr(u::YouTubeVideoOptionsWindow_Description))
                                                .text_size(px(13.0))
                                                .font_weight(FontWeight::SEMIBOLD),
                                        )
                                        .child(
                                            input()
                                                .multiline(true)
                                                .value(move || description.get())
                                                .on_change(move |v: &str| {
                                                    description.set(v.to_owned())
                                                })
                                                .flex_1()
                                                .p_2()
                                                .rounded(px(4.0))
                                                .bg(move || t.control_bg())
                                                .border_1()
                                                .border_color(move || t.control_border())
                                                .text_color(move || t.text()),
                                        ),
                                )
                                .child(
                                    view()
                                        .gap(px(5.0))
                                        .child(
                                            text(tr(u::YouTubeVideoOptionsWindow_Visibility))
                                                .text_size(px(13.0))
                                                .font_weight(FontWeight::SEMIBOLD),
                                        )
                                        .child(vis_row),
                                ),
                        )
                        .child(
                            view()
                                .flex_row()
                                .justify_end()
                                .gap(px(8.0))
                                .child(flow_action_button(
                                    t,
                                    tr(u::YouTubeVideoOptionsWindow_OK),
                                    ActionVariant::Primary,
                                    true,
                                    move || {
                                        send_reply(
                                            &reply_ok,
                                            PromptOutcome::Resolved(Some(YouTubeVideoOptions {
                                                title: title.get_untracked(),
                                                description: description.get_untracked(),
                                                visibility: visibility.get_untracked(),
                                            })),
                                        );
                                        flow.prompt_open.set(false);
                                        flow.prompt_slot.set(None);
                                    },
                                ))
                                .child(flow_action_button(
                                    t,
                                    tr(u::YouTubeVideoOptionsWindow_Cancel),
                                    ActionVariant::Secondary,
                                    true,
                                    move || {
                                        send_reply(&reply_cancel, PromptOutcome::Resolved(None));
                                        flow.prompt_open.set(false);
                                        flow.prompt_slot.set(None);
                                    },
                                )),
                        )
                        .into_element()
                }
                Some(PromptSession::PickInstance {
                    prompt,
                    selected,
                    reply,
                }) => {
                    let reply_ok = reply.clone();
                    let reply_cancel = reply;
                    let summary = format!(
                        "{} ({} -> {}): {}",
                        prompt.file_name, prompt.route_label, prompt.target_name, prompt.reason
                    );
                    let mut rows = view().flex_1().gap(px(6.0));
                    for opt in prompt.compatible_instances {
                        let opt_id = opt.id.clone();
                        let opt_id_check = opt.id.clone();
                        let opt_id_text = opt.id.clone();
                        let label = format!("{} ({})", opt.name, opt.uploader);
                        rows = rows.child(
                            nsh_base::button()
                                .on_press(move || selected.set(Some(opt_id.clone())))
                                .h(px(34.0))
                                .px_3()
                                .rounded(px(4.0))
                                .border_1()
                                .bg(move || {
                                    if selected.get().as_deref() == Some(opt_id_check.as_str()) {
                                        t.accent()
                                    } else {
                                        t.control_bg()
                                    }
                                })
                                .border_color(move || t.control_border())
                                .child(text(label).text_size(px(13.0)).text_color(move || {
                                    if selected.get().as_deref() == Some(opt_id_text.as_str()) {
                                        t.accent_fg()
                                    } else {
                                        t.text()
                                    }
                                })),
                        );
                    }
                    view()
                        .flex_1()
                        .bg(move || t.bg_main())
                        .text_color(move || t.text())
                        .child(flow_header(
                            t,
                            i::UPLOAD,
                            tr(m::InstancePickerWindow_ChooseDestination).to_owned(),
                            Some(SharedString::from(summary)),
                            None,
                        ))
                        .child(
                            view()
                                .flex_1()
                                .p(px(16.0))
                                .child(scroll().flex_1().child(rows)),
                        )
                        .child(
                            view()
                                .px(px(16.0))
                                .pb(px(16.0))
                                .flex_row()
                                .justify_end()
                                .gap(px(8.0))
                                .child(flow_action_button(
                                    t,
                                    tr(u::YouTubeVideoOptionsWindow_Cancel),
                                    ActionVariant::Secondary,
                                    true,
                                    move || {
                                        send_reply(&reply_cancel, PromptOutcome::Resolved(None));
                                        flow.prompt_open.set(false);
                                        flow.prompt_slot.set(None);
                                    },
                                ))
                                .child(
                                    nsh_base::button()
                                        .disabled(move || selected.get().is_none())
                                        .on_press(move || {
                                            if let Some(id) = selected.get_untracked() {
                                                send_reply(
                                                    &reply_ok,
                                                    PromptOutcome::Resolved(Some(id)),
                                                );
                                                flow.prompt_open.set(false);
                                                flow.prompt_slot.set(None);
                                            }
                                        })
                                        .h(px(32.0))
                                        .px_3()
                                        .rounded(px(4.0))
                                        .bg(move || t.accent())
                                        .border_1()
                                        .border_color(move || t.accent_border())
                                        .disabled_style(|s| s.opacity(0.45))
                                        .child(
                                            text(tr(m::InstancePickerWindow_UploadToSelected))
                                                .text_size(px(13.0))
                                                .text_color(move || t.accent_fg()),
                                        ),
                                ),
                        )
                        .into_element()
                }
                None => view().flex_1().into_element(),
            }
        })
}

// =============================================================================
// 4. Drag and drop upload floating target window
// =============================================================================

#[derive(Clone, Debug, PartialEq)]
pub struct DropWindowConfig {
    pub size: f32,
    pub offset: f32,
    pub alignment: ContentAlignment,
    pub normal_opacity: f32,
    pub hover_opacity: f32,
}

impl DropWindowConfig {
    pub fn from_app_config(config: &ApplicationConfig) -> Self {
        let size = config.other_i64("DropSize", 150).clamp(10, 300) as f32;
        let offset = config.other_i64("DropOffset", 5).max(0) as f32;
        let alignment = ContentAlignment::from_name(&config.other_str("DropAlignment"))
            .unwrap_or(ContentAlignment::BottomRight);
        let normal_opacity = config.other_i64("DropOpacity", 100).clamp(1, 255) as f32 / 255.0;
        let hover_opacity = config.other_i64("DropHoverOpacity", 255).clamp(1, 255) as f32 / 255.0;
        Self {
            size,
            offset,
            alignment,
            normal_opacity,
            hover_opacity,
        }
    }
}

pub fn open_drag_drop_upload(store: AppStore, task: Option<TaskSettings>) {
    store.active_flyout.set(None);
    store.flow.drag_drop_task.set(task);
    store.flow.drag_drop_over.set(false);
    store.flow.drag_drop_open.set(true);
    store
        .status_line
        .set("Drag and drop upload window open.".to_owned());
}

pub fn drag_drop_upload_window(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let flow = store.flow;
    let cfg = DropWindowConfig::from_app_config(&load_app_config());
    let mut attrs = WindowAttributes::default();
    attrs.level = Some(WindowLevel::Floating);
    attrs.resizable = Some(false);
    app_window()
        .id("drag-drop-upload")
        .kind(WindowKind::Popup)
        .title(move || { let _ = store.theme.language.get(); tr(m::DragDropUploadWindow_Title) })
        .default_size(size(px(cfg.size), px(cfg.size)))
        .default_position(WindowPosition::Center)
        .attributes(attrs)
        .open(move || flow.drag_drop_open.get())
        .on_close_press(move |_| {
            flow.drag_drop_open.set(false);
            flow.drag_drop_over.set(false);
        })
        .content(move || {
            let show_icon = cfg.size >= 35.0;
            let show_text = cfg.size >= 55.0;
            let icon_px = (cfg.size / 3.0).clamp(16.0, 42.0);
            let text_px = (cfg.size / 7.0).clamp(10.0, 20.0);

            view()
                .flex_1()
                .window_drag(true)
                .opacity(move || {
                    if flow.drag_drop_over.get() || flow.drag_drop_hover.get() {
                        cfg.hover_opacity
                    } else {
                        cfg.normal_opacity
                    }
                })
                .rounded(px(10.0))
                .bg(move || t.accent())
                .border_2()
                .border_color(move || t.accent_fg())
                .items_center()
                .justify_center()
                .gap(px(6.0))
                .p(px(8.0))
                .on_mouse_enter(move |_: &MouseEvent| flow.drag_drop_hover.set(true))
                .on_mouse_leave(move |_: &MouseEvent| flow.drag_drop_hover.set(false))
                .on_file_drag_enter(move |_: &FileDragEvent| flow.drag_drop_over.set(true))
                .on_file_drag_leave(move || flow.drag_drop_over.set(false))
                .on_file_drop(move |ev: &FileDropEvent| {
                    flow.drag_drop_over.set(false);
                    let paths: Vec<PathBuf> = ev
                        .uris
                        .iter()
                        .map(|u| PathBuf::from(u.strip_prefix("file://").unwrap_or(u.as_str())))
                        .collect();
                    let task = flow
                        .drag_drop_task
                        .get_untracked()
                        .unwrap_or_else(|| store.default_task_settings());
                    store.upload_files_batch(paths, task.clone());
                    for link in &ev.links {
                        store.shorten_url_value(link.clone(), task.clone());
                    }
                })
                .on_context_menu(move |e: &ContextMenuEvent| {
                    let items = vec![MenuItem::new(tr(m::AfterUploadWindow_Close)).on_select(
                        move || {
                            flow.drag_drop_open.set(false);
                        },
                    )];
                    let _ = popup_menu_at(items, e.page_position);
                })
                .child(when(
                    move || show_icon,
                    move || {
                        view()
                            .text_color(move || t.accent_fg())
                            .child(icon(i::UPLOAD, icon_px))
                    },
                ))
                .child(when(
                    move || show_text,
                    move || {
                        text(tr(m::DragDropUploadWindow_DropHere))
                            .text_size(px(text_px))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(move || t.accent_fg())
                    },
                ))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clipboard_upload_viewer_supports_enter_and_escape() {
        use nsh_engine::{EngineConfig, Root};
        use nsh_testing::Headless;

        crate::set_headless_for_tests(true);

        #[component]
        fn ClipboardProbe() -> impl IntoElement {
            let store = AppStore::with_history(false);
            view()
                .child(
                    app_window()
                        .id("clipboard-test-main")
                        .title("Clipboard test")
                        .content(move || {
                            // The probe buttons only open the dialog; keep its tab order isolated.
                            view()
                                .child(
                                    nsh_base::button()
                                        .focusable(false)
                                        .on_press(move || {
                                            open_clipboard_viewer_with_data(
                                                store,
                                                TaskSettings::default(),
                                                ClipboardPreviewData::Text("Sample clipboard text".into()),
                                            );
                                        })
                                        .child(text("Open clipboard text")),
                                )
                                .child(
                                    nsh_base::button()
                                        .focusable(false)
                                        .on_press(move || {
                                            open_clipboard_viewer_with_data(
                                                store,
                                                TaskSettings::default(),
                                                ClipboardPreviewData::Empty,
                                            );
                                        })
                                        .child(text("Open empty clipboard")),
                                )
                                .child(text(move || {
                                    format!("Queued uploads: {}", store.entries.get().len())
                                }))
                        }),
                )
                .child(upload_dialogs_window(store))
        }

        let mut config = EngineConfig::new(
            Root::of::<ClipboardProbe>().capabilities(crate::app_capabilities()),
        );
        config.environment.os = nsh_core::platform::Os::Linux;
        let mut app = Headless::start(config).unwrap();
        app.wait_for("Open clipboard text").unwrap();
        let heading = tr(m::ClipboardUploadWindow_ClipboardUpload);

        app.press("role:button[Open clipboard text]").unwrap();
        app.wait_for(heading).unwrap();
        app.press_key("enter").unwrap();
        assert!(!app.shows(heading));
        app.wait_for("Queued uploads: 1").unwrap();

        app.press("role:button[Open clipboard text]").unwrap();
        app.wait_for(heading).unwrap();
        app.press_key("escape").unwrap();
        assert!(!app.shows(heading));
        app.wait_for("Queued uploads: 1").unwrap();

        app.press("role:button[Open empty clipboard]").unwrap();
        app.wait_for(tr(m::ClipboardUploadWindow_Empty)).unwrap();
        app.press_key("enter").unwrap();
        assert!(app.shows(tr(m::ClipboardUploadWindow_Empty)));
        app.press_key("escape").unwrap();
        assert!(!app.shows(heading));
        app.wait_for("Queued uploads: 1").unwrap();

        // The preview and checkbox precede Cancel in the dialog's tab order.
        // A focused button takes precedence over the window's default Enter action.
        app.press("role:button[Open clipboard text]").unwrap();
        app.wait_for(heading).unwrap();
        app.press_key("tab").unwrap();
        app.press_key("tab").unwrap();
        app.press_key("tab").unwrap();
        app.press_key("enter").unwrap();
        assert!(!app.shows(heading));
        app.wait_for("Queued uploads: 1").unwrap();

        // The read-only preview remains focusable for keyboard navigation.
        // Enter confirms even when its multiline input has focus.
        app.press("role:button[Open clipboard text]").unwrap();
        app.wait_for(heading).unwrap();
        let preview = "id:clipboard-upload-text-preview";
        assert!(app.type_text(preview, "edited").is_err());
        app.press_key("tab").unwrap();
        app.press_key("backspace").unwrap();
        assert_eq!(
            app.screen().input_text(preview).unwrap(),
            Some("Sample clipboard text")
        );
        app.press_key("enter").unwrap();
        assert!(!app.shows(heading));
        app.wait_for("Queued uploads: 2").unwrap();
    }

    #[test]
    fn upload_dialog_validators_and_drop_config_work() {
        assert!(is_supported_url("https://getsharex.com/test?a=1"));
        assert!(is_supported_url("http://[::1]:8080/upload"));
        assert!(!is_supported_url("not a url"));
        assert!(!is_supported_url("https://"));

        assert_eq!(large_file_limit(0, false), None);
        assert_eq!(large_file_limit(100, false), Some(100_000_000));
        assert_eq!(large_file_limit(100, true), Some(104_857_600));

        let cfg = DropWindowConfig::from_app_config(&ApplicationConfig::default());
        assert_eq!(cfg.size, 150.0);
        assert_eq!(cfg.alignment, ContentAlignment::BottomRight);
    }

    #[test]
    fn nsh_interaction_headless_fallbacks_match_gpui() {
        let interaction = NshInteraction::headless();
        assert_eq!(
            interaction.input_box("Prompt", "default-val"),
            Some("default-val".to_owned())
        );
        assert_eq!(
            interaction.select(&["  ".to_owned(), "alpha".to_owned(), "beta".to_owned()]),
            Some("alpha".to_owned())
        );
        assert_eq!(interaction.select(&[]), None);
        interaction.output_box("Output", "hello");
        assert_eq!(interaction.email_dialog("a@b.c", "subj", "body"), None);

        let picker_prompt = InstancePickerPrompt {
            file_name: "clip.mp4".to_owned(),
            route_label: "Videos".to_owned(),
            target_name: "Missing".to_owned(),
            reason: "Not configured".to_owned(),
            compatible_instances: vec![sharex_uploaders::InstancePickerOption {
                id: "inst-1".to_owned(),
                name: "Primary".to_owned(),
                uploader: "YouTube".to_owned(),
            }],
        };
        assert_eq!(interaction.pick_instance(&picker_prompt), None);

        let yt = YouTubeVideoOptions {
            title: "Demo".to_owned(),
            description: "Desc".to_owned(),
            visibility: YouTubeVideoPrivacy::Unlisted,
        };
        assert_eq!(interaction.youtube_video_options(&yt), Some(yt));
        assert_eq!(
            youtube_visibility_label(YouTubeVideoPrivacy::Private),
            tr(u::YouTubeVideoPrivacy_Private)
        );
        assert_eq!(
            youtube_visibility_label(YouTubeVideoPrivacy::Public),
            tr(u::YouTubeVideoPrivacy_Public)
        );
        assert_eq!(
            youtube_visibility_label(YouTubeVideoPrivacy::Unlisted),
            tr(u::YouTubeVideoPrivacy_Unlisted)
        );
    }

    #[test]
    fn nsh_interaction_channel_round_trips_all_prompts() {
        let (tx, rx) = mpsc::sync_channel::<PromptRequest>(8);
        let interaction = NshInteraction::new(Some(Arc::new(tx)));

        let responder = std::thread::spawn(move || {
            for _ in 0..6 {
                match rx.recv().expect("prompt request") {
                    PromptRequest::InputBox { reply, .. } => {
                        let _ = reply.send(PromptOutcome::Resolved(Some("typed".to_owned())));
                    }
                    PromptRequest::Select { values, reply } => {
                        let _ = reply.send(PromptOutcome::Resolved(values.get(1).cloned()));
                    }
                    PromptRequest::OutputBox { reply, .. } => {
                        let _ = reply.send(PromptOutcome::Resolved(()));
                    }
                    PromptRequest::Email {
                        to_email,
                        subject,
                        body,
                        reply,
                    } => {
                        let _ = reply.send(PromptOutcome::Resolved(Some(EmailPromptResult {
                            to_email: format!("sent-{to_email}"),
                            subject,
                            body,
                        })));
                    }
                    PromptRequest::YouTube { mut options, reply } => {
                        options.visibility = YouTubeVideoPrivacy::Public;
                        let _ = reply.send(PromptOutcome::Resolved(Some(options)));
                    }
                    PromptRequest::PickInstance { prompt, reply } => {
                        let id = prompt.compatible_instances[0].id.clone();
                        let _ = reply.send(PromptOutcome::Resolved(Some(id)));
                    }
                }
            }
        });

        assert_eq!(interaction.input_box("T", "d"), Some("typed".to_owned()));
        assert_eq!(
            interaction.select(&["first".to_owned(), "second".to_owned()]),
            Some("second".to_owned())
        );
        interaction.output_box("Out", "payload");
        assert_eq!(
            interaction.email_dialog("user@example.com", "Hi", "Body"),
            Some(EmailPromptResult {
                to_email: "sent-user@example.com".to_owned(),
                subject: "Hi".to_owned(),
                body: "Body".to_owned(),
            })
        );
        let yt_in = YouTubeVideoOptions {
            title: "Clip".to_owned(),
            description: "Notes".to_owned(),
            visibility: YouTubeVideoPrivacy::Private,
        };
        let yt_out = interaction.youtube_video_options(&yt_in).unwrap();
        assert_eq!(yt_out.visibility, YouTubeVideoPrivacy::Public);

        let picker_prompt = InstancePickerPrompt {
            file_name: "a.png".to_owned(),
            route_label: "PNG".to_owned(),
            target_name: "Old".to_owned(),
            reason: "Invalid".to_owned(),
            compatible_instances: vec![sharex_uploaders::InstancePickerOption {
                id: "inst-42".to_owned(),
                name: "Backup".to_owned(),
                uploader: "Imgur".to_owned(),
            }],
        };
        assert_eq!(
            interaction.pick_instance(&picker_prompt),
            Some("inst-42".to_owned())
        );
        responder.join().unwrap();
    }
}
