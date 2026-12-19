//! Upload confirmation dialogs, upload dialogs (Shorten URL, Upload URL, Text, Clipboard,
//! Folder upload, InputBox, OutputBox), and Drag-and-drop upload floating target (#2009).

use std::path::PathBuf;
use std::sync::Arc;

use image::RgbaImage;
use nsh_base::input;
use nsh_core::{
    desktop::{WindowAttributes, WindowKind, WindowLevel, WindowPosition},
    element::{
        AnyElement, ImageSrc,
        desktop::{MenuItem, popup_menu_at, window as app_window},
        scroll,
    },
    file_dialog::OpenDialog,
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
    let picked = pick_paths(OpenDialog::folders().title(crate::store::upload_dialog_title(tr(m::UploadManager_UploadFolder_Folder_upload))));
    spawn(async move {
        let Ok(Some(paths)) = picked.await else {
            return;
        };
        let Some(folder) = paths.into_iter().next() else {
            return;
        };
        store.upload_folder_path(folder, task);
    });
}

fn submit_upload_dialog(store: AppStore, session: UploadDialogSession) {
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
                store.upload_text_value(txt, session.task);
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
                                    .multiline(true)
                                    .value(move || txt_val.clone())
                                    .on_change(|_: &str| {})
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

            let session_submit = session.clone();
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
                                    move || {
                                        flow.dialog_open.set(false);
                                        flow.dialog_slot.set(None);
                                    },
                                ))
                                .child(
                                    nsh_base::button()
                                        .disabled(move || !can_submit())
                                        .on_press(move || {
                                            submit_upload_dialog(store, session_submit.clone());
                                        })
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
// 3. InputBox & OutputBox dialogs
// =============================================================================

#[derive(Clone)]
#[allow(dead_code)]
pub enum PromptSession {
    InputBox {
        title: String,
        value: String,
        ok_label: String,
        cancel_label: String,
        on_submit: Option<Arc<dyn Fn(Option<String>) + Send + Sync>>,
    },
    OutputBox {
        title: String,
        text: String,
    },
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
        value: default,
        ok_label: ok_label.unwrap_or("OK").to_owned(),
        cancel_label: cancel_label.unwrap_or("Cancel").to_owned(),
        on_submit: Some(Arc::new(on_submit)),
    }));
    store.flow.prompt_rev.update(|n| *n += 1);
    store.flow.prompt_open.set(true);
}

#[allow(dead_code)]
pub fn open_output_box(store: AppStore, title: String, text: String) {
    store
        .flow
        .prompt_slot
        .set(Some(PromptSession::OutputBox { title, text }));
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
                None => tr(h::InputBoxWindow_Default_title).to_owned(),
            }
        })
        .default_size(size(px(640.0), px(420.0)))
        .default_position(WindowPosition::Center)
        .attributes(attrs)
        .open(move || flow.prompt_open.get())
        .on_close_press(move |_| {
            if let Some(PromptSession::InputBox {
                on_submit: Some(cb), ..
            }) = flow.prompt_slot.get_untracked()
            {
                cb(None);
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
                    ..
                }) => {
                    let val_ok = value.clone();
                    let cb_ok = on_submit.clone();
                    let cb_cancel = on_submit;
                    view()
                        .flex_1()
                        .p(px(16.0))
                        .gap(px(12.0))
                        .bg(move || t.bg_main())
                        .text_color(move || t.text())
                        .child(
                            input()
                                .value(move || value.clone())
                                .on_change(move |v: &str| {
                                    flow.prompt_slot.update(|slot| {
                                        if let Some(PromptSession::InputBox { value, .. }) = slot {
                                            *value = v.to_owned();
                                        }
                                    });
                                })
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
                                        let submitted = match flow.prompt_slot.get_untracked() {
                                            Some(PromptSession::InputBox { value, .. }) => value,
                                            _ => val_ok.clone(),
                                        };
                                        if let Some(ref cb) = cb_ok {
                                            cb(Some(submitted));
                                        }
                                        flow.prompt_open.set(false);
                                        flow.prompt_slot.set(None);
                                    },
                                )),
                        )
                        .into_element()
                }
                Some(PromptSession::OutputBox { text: body_text, .. }) => {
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
                                        if !headless()
                                            && let Ok(mut cb) = arboard::Clipboard::new()
                                        {
                                            let _ = cb.set_text(body_copy.clone());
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
                                        flow.prompt_open.set(false);
                                        flow.prompt_slot.set(None);
                                    },
                                )),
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
}
