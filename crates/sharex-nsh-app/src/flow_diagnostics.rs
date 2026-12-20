//! Upload response inspector (`response_window`), error window (`error_window`),
//! and task toast notifications (`notification`) (#2009).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use image::RgbaImage;
use nsh_base::{button, input};
use nsh_core::{
    desktop::{WindowAttributes, WindowKind, WindowLevel, WindowPosition},
    element::{AnyElement, ImageSrc, desktop::window as app_window, image as nsh_image},
    geometry::{px, size},
    prelude::*,
};
use sharex_core::{
    AfterCaptureTasks, ToastClickAction,
    settings::task::{NotificationActionButton, TaskSettingsGeneral},
    text::enum_description,
};
use sharex_icons::app as i;
use sharex_l10n::{helpers as h, main as m, tr, uploaders as u};
use sharex_nsh_ui::{ActionVariant, card, choice_chip, icon};
use sharex_uploaders::{UploadResult, http::ResponseInfo};

use crate::{
    capture_service,
    flow_capture_upload::{danger_color, flow_action_button, flow_header},
    main_task_menu::open_url_safe,
    store::{AppStore, CaptureEntry},
    store_settings::headless,
};

pub const GITHUB_ISSUES_URL: &str = "https://github.com/ShareX/ShareX/issues?q=is%3Aissue";

// =============================================================================
// 1. Response window
// =============================================================================

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResponseTab {
    Result,
    ResponseInfo,
    ResponseText,
}

#[derive(Clone)]
pub struct ResponseSession {
    pub result: UploadResult,
    pub tab: ResponseTab,
    pub response_text_edit: String,
    pub format_error: Option<String>,
}

fn append_info(out: &mut String, name: &str, value: &str) {
    if value.is_empty() {
        return;
    }
    if !out.is_empty() {
        out.push_str("\n\n");
    }
    out.push_str(name);
    out.push_str(":\n");
    out.push_str(value);
}

pub fn build_result_text(result: &UploadResult) -> String {
    let mut text = String::new();
    append_info(&mut text, tr(u::ResponseWindow_Shortened_URL), &result.shortened_url);
    append_info(&mut text, tr(u::ResponseWindow_URL), &result.url);
    append_info(&mut text, tr(u::ResponseWindow_Thumbnail_URL), &result.thumbnail_url);
    append_info(&mut text, tr(u::ResponseWindow_Deletion_URL), &result.deletion_url);
    if result.is_error() {
        append_info(&mut text, tr(u::Common_Error), &result.errors_text());
    }
    if text.is_empty() {
        tr(u::ResponseWindow_No_result_details_are_available).to_owned()
    } else {
        text
    }
}

pub fn build_response_info_text(info: &ResponseInfo) -> String {
    let mut text = String::new();
    let status = format!("({}) {}", info.status, info.status_text);
    append_info(&mut text, tr(u::ResponseWindow_Status_code), &status);
    append_info(&mut text, tr(u::ResponseWindow_Response_URL), &info.url);
    if !info.headers.is_empty() {
        let headers = info
            .headers
            .iter()
            .map(|(k, v)| format!("{k}: {v}"))
            .collect::<Vec<_>>()
            .join("\n");
        append_info(&mut text, tr(u::ResponseWindow_Headers), &headers);
    }
    append_info(&mut text, tr(u::ResponseWindow_Response_text), &info.text);
    text
}

pub fn raw_response_text(result: &UploadResult) -> &str {
    result
        .response_info
        .as_ref()
        .map(|i| i.text.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(result.response.as_str())
}

pub fn format_json(input_text: &str) -> Result<String, String> {
    let parsed: serde_json::Value =
        serde_json::from_str(input_text).map_err(|e| e.to_string())?;
    serde_json::to_string_pretty(&parsed).map_err(|e| e.to_string())
}

pub fn format_xml(input_text: &str) -> Result<String, String> {
    let trimmed = input_text.trim();
    if trimmed.is_empty() || !trimmed.starts_with('<') {
        return Err("invalid XML".to_owned());
    }
    let mut out = String::new();
    let mut depth: i32 = 0;
    let mut i = 0;
    let bytes = trimmed.as_bytes();
    while i < bytes.len() {
        if bytes[i] == b'<' {
            let Some(end_rel) = trimmed[i..].find('>') else {
                return Err("unclosed tag".to_owned());
            };
            let tag = &trimmed[i..=i + end_rel];
            let is_closing = tag.starts_with("</");
            let is_self_closing =
                tag.ends_with("/>") || tag.starts_with("<?") || tag.starts_with("<!");
            if is_closing {
                depth = (depth - 1).max(0);
            }
            if !out.is_empty() {
                out.push('\n');
            }
            for _ in 0..depth {
                out.push_str("  ");
            }
            out.push_str(tag);
            if !is_closing && !is_self_closing {
                depth += 1;
            }
            i += end_rel + 1;
        } else {
            let next_lt = trimmed[i..].find('<').unwrap_or(trimmed.len() - i);
            let txt = trimmed[i..i + next_lt].trim();
            if !txt.is_empty() {
                out.push_str(txt);
            }
            i += next_lt;
        }
    }
    Ok(out)
}

fn copy_text(store: AppStore, value: String, label: &str) {
    match crate::tool_windows::copy_text_to_clipboard(value) {
        Ok(()) => store.status_line.set(format!("Copied {label}.")),
        Err(error) => store.status_line.set(error),
    }
}

pub fn open_response_window(store: AppStore, result: UploadResult) {
    let raw = raw_response_text(&result).to_owned();
    store.flow.response_slot.set(Some(ResponseSession {
        result,
        tab: ResponseTab::Result,
        response_text_edit: raw,
        format_error: None,
    }));
    store.flow.response_rev.update(|n| *n += 1);
    store.flow.response_open.set(true);
    store.status_line.set("Response window open.".to_owned());
}

pub fn open_entry_response(store: AppStore, entry: &CaptureEntry) {
    let result = entry.upload_result.clone().unwrap_or_else(|| {
        let mut r = UploadResult::default();
        if let Some(ref u) = entry.url {
            r.url = u.clone();
        }
        if let Some(ref s) = entry.shortened_url {
            r.shortened_url = s.clone();
        }
        if let Some(ref th) = entry.thumbnail_url {
            r.thumbnail_url = th.clone();
        }
        if let Some(ref d) = entry.deletion_url {
            r.deletion_url = d.clone();
        }
        if let Some(ref e) = entry.error {
            r.errors.push(e.clone());
        }
        r
    });
    open_response_window(store, result);
}

pub fn response_window(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let flow = store.flow;
    let mut attrs = WindowAttributes::default();
    attrs.min_size = Some(Some(size(px(640.0), px(440.0))));
    app_window()
        .id("response-window")
        .title(move || { let _ = store.theme.language.get(); tr(u::ResponseWindow_ShareX_Response) })
        .default_size(size(px(820.0), px(600.0)))
        .default_position(WindowPosition::Center)
        .attributes(attrs)
        .open(move || flow.response_open.get())
        .on_close_press(move |_| {
            flow.response_open.set(false);
            flow.response_slot.set(None);
        })
        .content(move || {
            let _ = flow.response_rev.get();
            let Some(session) = flow.response_slot.get_untracked() else {
                return view().flex_1();
            };
            let res = &session.result;
            let is_err = res.is_error();
            let subtitle = if is_err {
                tr(u::ResponseWindow_The_upload_completed_with_an_error)
            } else {
                tr(u::ResponseWindow_Inspect_the_URLs_and_response_returned_by_the_destination)
            };

            let tab_bar = view()
                .flex_row()
                .gap(px(8.0))
                .child(choice_chip(
                    t,
                    tr(u::ResponseWindow_Result),
                    move || session.tab == ResponseTab::Result,
                    move || {
                        flow.response_slot.update(|slot| {
                            if let Some(s) = slot {
                                s.tab = ResponseTab::Result;
                                s.format_error = None;
                            }
                        });
                        flow.response_rev.update(|n| *n += 1);
                    },
                ))
                .child(choice_chip(
                    t,
                    tr(u::ResponseWindow_Response_info),
                    move || session.tab == ResponseTab::ResponseInfo,
                    move || {
                        flow.response_slot.update(|slot| {
                            if let Some(s) = slot {
                                s.tab = ResponseTab::ResponseInfo;
                                s.format_error = None;
                            }
                        });
                        flow.response_rev.update(|n| *n += 1);
                    },
                ))
                .child(choice_chip(
                    t,
                    tr(u::ResponseWindow_Response_text),
                    move || session.tab == ResponseTab::ResponseText,
                    move || {
                        flow.response_slot.update(|slot| {
                            if let Some(s) = slot {
                                s.tab = ResponseTab::ResponseText;
                            }
                        });
                        flow.response_rev.update(|n| *n += 1);
                    },
                ));

            let (body, footer): (AnyElement, AnyElement) = match session.tab {
                ResponseTab::Result => {
                    let result_txt = build_result_text(res);
                    let short_u = res.shortened_url.clone();
                    let normal_u = res.url.clone();
                    let thumb_u = res.thumbnail_url.clone();
                    let del_u = res.deletion_url.clone();
                    let has_short = !short_u.is_empty();
                    let has_url = !normal_u.is_empty();
                    let has_thumb = !thumb_u.is_empty();
                    let has_del = !del_u.is_empty();
                    let open_target = if has_short {
                        short_u.clone()
                    } else {
                        normal_u.clone()
                    };
                    let body = card(t)
                        .flex_1()
                        .child(
                            input()
                                .multiline(true)
                                .value(move || result_txt.clone())
                                .on_change(|_: &str| {})
                                .flex_1()
                                .p_2()
                                .rounded(px(4.0))
                                .bg(move || t.control_bg())
                                .border_1()
                                .border_color(move || t.control_border())
                                .text_color(move || t.text()),
                        )
                        .into_element();
                    let footer = view()
                        .flex_row()
                        .flex_wrap()
                        .gap(px(8.0))
                        .child(flow_action_button(
                            t,
                            tr(u::ResponseWindow_Copy_shortened_URL),
                            ActionVariant::Secondary,
                            has_short,
                            move || copy_text(store, short_u.clone(), "shortened URL"),
                        ))
                        .child(flow_action_button(
                            t,
                            tr(u::ResponseWindow_Copy_URL),
                            ActionVariant::Secondary,
                            has_url,
                            move || copy_text(store, normal_u.clone(), "URL"),
                        ))
                        .child(flow_action_button(
                            t,
                            tr(u::ResponseWindow_Open_URL),
                            ActionVariant::Primary,
                            has_url || has_short,
                            move || {
                                if !open_target.is_empty() {
                                    open_url_safe(&open_target);
                                }
                            },
                        ))
                        .child(flow_action_button(
                            t,
                            tr(u::ResponseWindow_Copy_thumbnail_URL),
                            ActionVariant::Secondary,
                            has_thumb,
                            move || copy_text(store, thumb_u.clone(), "thumbnail URL"),
                        ))
                        .child(flow_action_button(
                            t,
                            tr(u::ResponseWindow_Copy_deletion_URL),
                            ActionVariant::Secondary,
                            has_del,
                            move || copy_text(store, del_u.clone(), "deletion URL"),
                        ))
                        .into_element();
                    (body, footer)
                }
                ResponseTab::ResponseInfo => {
                    let info_opt = res.response_info.as_ref();
                    let has_info = info_opt.is_some();
                    let info_txt = info_opt
                        .map(build_response_info_text)
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| {
                            tr(u::ResponseWindow_No_response_information_is_available).to_owned()
                        });
                    let resp_url = info_opt.map(|i| i.url.clone()).unwrap_or_default();
                    let has_resp_url = !resp_url.is_empty();
                    let info_copy = info_txt.clone();
                    let body = card(t)
                        .flex_1()
                        .child(
                            input()
                                .multiline(true)
                                .value(move || info_txt.clone())
                                .on_change(|_: &str| {})
                                .flex_1()
                                .p_2()
                                .rounded(px(4.0))
                                .bg(move || t.control_bg())
                                .border_1()
                                .border_color(move || t.control_border())
                                .text_color(move || t.text()),
                        )
                        .into_element();
                    let footer = view()
                        .flex_row()
                        .gap(px(8.0))
                        .child(flow_action_button(
                            t,
                            tr(u::ResponseWindow_Copy_response_info),
                            ActionVariant::Secondary,
                            has_info,
                            move || copy_text(store, info_copy.clone(), "response info"),
                        ))
                        .child(flow_action_button(
                            t,
                            tr(u::ResponseWindow_Open_response_URL),
                            ActionVariant::Primary,
                            has_resp_url,
                            move || {
                                if !resp_url.is_empty() {
                                    open_url_safe(&resp_url);
                                }
                            },
                        ))
                        .into_element();
                    (body, footer)
                }
                ResponseTab::ResponseText => {
                    let edit_txt = session.response_text_edit.clone();
                    let has_text = !edit_txt.is_empty();
                    let has_format_err = session.format_error.is_some();
                    let format_err = session.format_error.clone().unwrap_or_default();
                    let copy_txt = edit_txt.clone();
                    let body = card(t)
                        .flex_1()
                        .gap(px(8.0))
                        .child(
                            input()
                                .multiline(true)
                                .value(move || edit_txt.clone())
                                .on_change(move |v: &str| {
                                    flow.response_slot.update(|slot| {
                                        if let Some(s) = slot {
                                            s.response_text_edit = v.to_owned();
                                            s.format_error = None;
                                        }
                                    });
                                    flow.response_rev.update(|n| *n += 1);
                                })
                                .flex_1()
                                .p_2()
                                .rounded(px(4.0))
                                .bg(move || t.control_bg())
                                .border_1()
                                .border_color(move || t.control_border())
                                .text_color(move || t.text()),
                        )
                        .child(when(
                            move || has_format_err,
                            move || {
                                text(format_err.clone())
                                    .text_size(px(12.0))
                                    .text_color(move || danger_color(t))
                            },
                        ))
                        .into_element();
                    let footer = view()
                        .flex_row()
                        .gap(px(8.0))
                        .child(flow_action_button(
                            t,
                            tr(u::ResponseWindow_JSON_format),
                            ActionVariant::Secondary,
                            has_text,
                            move || {
                                flow.response_slot.update(|slot| {
                                    if let Some(s) = slot {
                                        match format_json(&s.response_text_edit) {
                                            Ok(fmt) => {
                                                s.response_text_edit = fmt;
                                                s.format_error = None;
                                            }
                                            Err(_) => {
                                                s.format_error = Some(
                                                    tr(u::ResponseWindow_JSON_formatting_failed)
                                                        .to_owned(),
                                                );
                                            }
                                        }
                                    }
                                });
                                flow.response_rev.update(|n| *n += 1);
                            },
                        ))
                        .child(flow_action_button(
                            t,
                            tr(u::ResponseWindow_XML_format),
                            ActionVariant::Secondary,
                            has_text,
                            move || {
                                flow.response_slot.update(|slot| {
                                    if let Some(s) = slot {
                                        match format_xml(&s.response_text_edit) {
                                            Ok(fmt) => {
                                                s.response_text_edit = fmt;
                                                s.format_error = None;
                                            }
                                            Err(_) => {
                                                s.format_error = Some(
                                                    tr(u::ResponseWindow_XML_formatting_failed)
                                                        .to_owned(),
                                                );
                                            }
                                        }
                                    }
                                });
                                flow.response_rev.update(|n| *n += 1);
                            },
                        ))
                        .child(flow_action_button(
                            t,
                            tr(u::ResponseWindow_Copy_response),
                            ActionVariant::Primary,
                            has_text,
                            move || copy_text(store, copy_txt.clone(), "response text"),
                        ))
                        .into_element();
                    (body, footer)
                }
            };

            view()
                .flex_1()
                .bg(move || t.bg_main())
                .text_color(move || t.text())
                .child(flow_header(
                    t,
                    if is_err { i::WARNING } else { i::CODE },
                    tr(u::ResponseWindow_Upload_response),
                    Some(SharedString::from(subtitle)),
                    Some(!is_err),
                ))
                .child(
                    view()
                        .flex_1()
                        .min_h(px(0.0))
                        .p(px(16.0))
                        .gap(px(10.0))
                        .child(tab_bar)
                        .child(body)
                        .child(footer),
                )
        })
}

// =============================================================================
// 2. Error window
// =============================================================================

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ErrorSession {
    pub title: String,
    pub message: String,
    pub log_file: Option<PathBuf>,
    pub bug_report_url: Option<String>,
    pub unhandled_exception: bool,
}

pub fn task_errors_text(entry: &CaptureEntry) -> Option<String> {
    if let Some(ref res) = entry.upload_result
        && res.is_error()
    {
        let txt = res.errors_text();
        if !txt.is_empty() {
            return Some(txt);
        }
    }
    entry.error.clone().filter(|s| !s.is_empty())
}

pub fn default_log_file() -> Option<PathBuf> {
    capture_service::history_db_path()
        .parent()
        .map(|d| d.join("ShareX-Log.txt"))
}

pub fn open_error_window(store: AppStore, session: ErrorSession) {
    store.flow.error_slot.set(Some(session));
    store.flow.error_rev.update(|n| *n += 1);
    store.flow.error_open.set(true);
    store.status_line.set("Error window open.".to_owned());
}

/// What `FileHelpers.OpenFile` says of a file that is gone: "File does not exist:" and the path below it.
pub(crate) fn file_not_exist_text(path: &Path) -> String {
    format!("{}\n{}", tr(h::Helpers_OpenFile_File_not_exist_), path.display())
}

/// `FileHelpers.OpenFile`: opens `path` when the file is there, else says it is not, in a window captioned "ShareX".
/// Returns whether it opened. A headless run opens nothing.
pub(crate) fn open_existing_file(store: AppStore, path: &Path) -> bool {
    if path.is_file() {
        if !headless() {
            sharex_core::shell::open_path(path);
        }
        return true;
    }
    open_error_window(
        store,
        ErrorSession {
            title: "ShareX".to_owned(),
            message: file_not_exist_text(path),
            log_file: None,
            bug_report_url: None,
            unhandled_exception: false,
        },
    );
    false
}

pub fn open_task_errors(store: AppStore, entry: &CaptureEntry) {
    let message = task_errors_text(entry).unwrap_or_else(|| "Unknown task error.".to_owned());
    open_error_window(
        store,
        ErrorSession {
            title: tr(m::UploadInfoManager_ShowErrors_Upload_errors).to_owned(),
            message,
            log_file: default_log_file(),
            bug_report_url: Some(GITHUB_ISSUES_URL.to_owned()),
            unhandled_exception: false,
        },
    );
}

pub fn error_window(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let flow = store.flow;
    let mut attrs = WindowAttributes::default();
    attrs.level = Some(WindowLevel::Floating);
    attrs.min_size = Some(Some(size(px(620.0), px(440.0))));
    app_window()
        .id("error-window")
        .title(move || { let _ = store.theme.language.get(); tr(h::ErrorWindow_Title) })
        .default_size(size(px(760.0), px(560.0)))
        .default_position(WindowPosition::Center)
        .attributes(attrs)
        .open(move || flow.error_open.get())
        .on_close_press(move |_| {
            flow.error_open.set(false);
            flow.error_slot.set(None);
        })
        .content(move || {
            let _ = flow.error_rev.get();
            let Some(session) = flow.error_slot.get_untracked() else {
                return view().flex_1();
            };
            let bug_url = session.bug_report_url.clone().unwrap_or_default();
            let has_bug = !bug_url.is_empty();
            let log_path = session.log_file.clone().unwrap_or_default();
            let has_log = session.log_file.as_deref().is_some_and(Path::is_file);
            let unhandled = session.unhandled_exception;
            let err_title = session.title.clone();
            let err_msg = session.message.clone();

            view()
                .flex_1()
                .bg(move || t.bg_main())
                .text_color(move || t.text())
                .child(flow_header(
                    t,
                    i::WARNING,
                    tr(h::ErrorWindow_Heading),
                    Some(SharedString::from(tr(h::ErrorWindow_Description))),
                    Some(false),
                ))
                .child(
                    view()
                        .flex_1()
                        .min_h(px(0.0))
                        .p(px(16.0))
                        .gap(px(10.0))
                        .child(
                            card(t).child(
                                text(err_title)
                                    .text_size(px(13.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(move || t.text()),
                            ),
                        )
                        .child(
                            card(t).flex_1().child(
                                input()
                                    .multiline(true)
                                    .value(move || err_msg.clone())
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
                                .items_center()
                                .justify_between()
                                .child(
                                    view()
                                        .flex_row()
                                        .gap(px(8.0))
                                        .child(when(
                                            move || has_bug,
                                            move || {
                                                let bug_url = bug_url.clone();
                                                flow_action_button(
                                                    t,
                                                    tr(h::ErrorWindow_Send_bug_report),
                                                    ActionVariant::Secondary,
                                                    true,
                                                    move || open_url_safe(&bug_url),
                                                )
                                            },
                                        ))
                                        .child(when(
                                            move || has_log,
                                            move || {
                                                let log_path = log_path.clone();
                                                flow_action_button(
                                                    t,
                                                    tr(h::ErrorWindow_Open_log_file),
                                                    ActionVariant::Secondary,
                                                    true,
                                                    move || {
                                                        if !headless() {
                                                            sharex_core::shell::open_path(&log_path);
                                                        }
                                                    },
                                                )
                                            },
                                        )),
                                )
                                .child(
                                    view()
                                        .flex_row()
                                        .gap(px(8.0))
                                        .child(when(
                                            move || unhandled,
                                            move || {
                                                view()
                                                    .flex_row()
                                                    .gap(px(8.0))
                                                    .child(flow_action_button(
                                                        t,
                                                        tr(h::ErrorWindow_Continue),
                                                        ActionVariant::Primary,
                                                        true,
                                                        move || {
                                                            flow.error_open.set(false);
                                                            flow.error_slot.set(None);
                                                        },
                                                    ))
                                                    .child(flow_action_button(
                                                        t,
                                                        tr(h::ErrorWindow_Quit),
                                                        ActionVariant::Secondary,
                                                        true,
                                                        move || {
                                                            flow.error_open.set(false);
                                                            if !headless() {
                                                                nsh_core::element::desktop::quit();
                                                            }
                                                        },
                                                    ))
                                            },
                                        ))
                                        .child(when(
                                            move || !unhandled,
                                            move || {
                                                flow_action_button(
                                                    t,
                                                    tr(h::ErrorWindow_OK),
                                                    ActionVariant::Primary,
                                                    true,
                                                    move || {
                                                        flow.error_open.set(false);
                                                        flow.error_slot.set(None);
                                                    },
                                                )
                                            },
                                        )),
                                ),
                        ),
                )
        })
}

// =============================================================================
// 3. Toast notification window (`notification.rs`)
// =============================================================================

#[derive(Clone)]
#[allow(dead_code)]
pub struct ToastSession {
    pub title: String,
    pub text: String,
    pub url: Option<String>,
    pub file_path: Option<PathBuf>,
    pub preview: Option<(ImageSrc, u32, u32)>,
    pub image: Option<Arc<RgbaImage>>,
    pub is_error: bool,
    pub left_click: ToastClickAction,
    pub right_click: ToastClickAction,
    pub middle_click: ToastClickAction,
    pub buttons: Vec<NotificationActionButton>,
    pub duration_secs: f32,
}

fn action_icon(action: ToastClickAction) -> &'static str {
    match action {
        ToastClickAction::AnnotateImage => i::ANNOTATE,
        ToastClickAction::CopyImageToClipboard => i::COPY,
        ToastClickAction::CopyFile => i::FILES,
        ToastClickAction::CopyFilePath => i::CLIPBOARD,
        ToastClickAction::CopyUrl => i::LINK,
        ToastClickAction::OpenFile | ToastClickAction::OpenUrl => i::EXTERNAL_LINK,
        ToastClickAction::OpenFolder => i::FOLDER_OPEN,
        ToastClickAction::Upload => i::UPLOAD,
        ToastClickAction::PinToScreen => i::PIN,
        ToastClickAction::DeleteFile => i::TRASH,
        ToastClickAction::CloseNotification => i::CLOSE,
    }
}

fn run_toast_action(
    store: AppStore,
    action: ToastClickAction,
    session: &ToastSession,
    dismiss: bool,
) {
    let file = session
        .file_path
        .clone()
        .filter(|p| !p.as_os_str().is_empty());
    match action {
        ToastClickAction::CloseNotification => store.flow.close_toast(),
        ToastClickAction::OpenUrl => {
            if let Some(ref url) = session.url {
                store.open_external_url(url);
            } else if let Some(ref path) = file
                && !headless()
            {
                sharex_core::shell::open_path(path);
            }
        }
        ToastClickAction::OpenFile => {
            if let Some(ref path) = file {
                open_existing_file(store, path);
            }
        }
        ToastClickAction::OpenFolder => {
            if let Some(ref path) = file
                && !headless()
            {
                sharex_core::shell::show_in_explorer(path);
            }
        }
        ToastClickAction::CopyUrl => {
            if let Some(url) = session
                .url
                .clone()
                .or_else(|| file.as_ref().map(|p| p.to_string_lossy().into_owned()))
            {
                copy_text(store, url, "URL");
            }
        }
        ToastClickAction::CopyFilePath => {
            if let Some(ref path) = file {
                copy_text(store, path.to_string_lossy().into_owned(), "file path");
            }
        }
        ToastClickAction::CopyFile => {
            if let Some(ref path) = file
                && !headless()
            {
                let _ = sharex_core::clipboard::copy_file(path);
            }
        }
        ToastClickAction::CopyImageToClipboard => {
            if !headless() {
                if let Some(ref img) = session.image {
                    let _ = sharex_core::clipboard::copy_image(img);
                } else if let Some(ref path) = file {
                    let _ = sharex_core::clipboard::copy_image_from_file(path);
                }
            }
        }
        ToastClickAction::AnnotateImage => {
            if let Some(ref img) = session.image {
                store.open_editor_with_image((**img).clone());
            } else if let Some(ref path) = file {
                store.open_editor_from_file(path);
            }
        }
        ToastClickAction::Upload => {
            let mut task = store.default_task_settings();
            task.after_capture_job = AfterCaptureTasks::UploadImageToHost;
            if let Some(ref img) = session.image {
                store.record_captured_image_with_task((**img).clone(), "Toast", task, false);
            } else if let Some(path) = file {
                store.upload_file_path(path, task);
            }
        }
        ToastClickAction::PinToScreen | ToastClickAction::DeleteFile => {
            store.status_line.set(format!(
                "Toast action: {}",
                enum_description("ToastClickAction", action.name())
            ));
        }
    }
    if dismiss && action != ToastClickAction::CloseNotification {
        store.flow.close_toast();
    }
}

pub fn show_task_completed_toast(
    store: AppStore,
    general: &TaskSettingsGeneral,
    entry: &CaptureEntry,
) {
    if !general.show_toast_notification_after_task_completed {
        return;
    }
    if !headless()
        && general.disable_notifications_on_fullscreen
        && sharex_tools::inspect_window::is_active_window_fullscreen()
    {
        return;
    }
    let body_text = entry
        .shortened_url
        .clone()
        .or_else(|| entry.url.clone())
        .or_else(|| entry.path.clone())
        .unwrap_or_else(|| entry.label.clone());
    if body_text.is_empty() && entry.image_preview.is_none() {
        return;
    }
    let title = format!(
        "ShareX - {}",
        tr(m::TaskManager_task_UploadCompleted_ShareX___Task_completed)
    );
    show_toast_session(
        store,
        ToastSession {
            title,
            text: body_text,
            url: entry.shortened_url.clone().or_else(|| entry.url.clone()),
            file_path: entry.path.as_deref().map(PathBuf::from),
            preview: entry.image_preview.clone(),
            image: None,
            is_error: false,
            left_click: general.toast_window_left_click_action,
            right_click: general.toast_window_right_click_action,
            middle_click: general.toast_window_middle_click_action,
            buttons: general.toast_window_buttons.clone(),
            duration_secs: general.toast_window_duration,
        },
    );
}

/// A task's tip (GPUI `show_task_tip`): a short "ShareX" toast, shown only when the task shows
/// notifications (`ShowToastNotificationAfterTaskCompleted`).
pub fn show_task_tip(store: AppStore, general: &TaskSettingsGeneral, text: &str) {
    if !general.show_toast_notification_after_task_completed {
        return;
    }
    show_toast_session(
        store,
        ToastSession {
            title: "ShareX".to_owned(),
            text: text.to_owned(),
            url: None,
            file_path: None,
            preview: None,
            image: None,
            is_error: false,
            left_click: ToastClickAction::CloseNotification,
            right_click: ToastClickAction::CloseNotification,
            middle_click: ToastClickAction::CloseNotification,
            buttons: Vec::new(),
            duration_secs: general.toast_window_duration,
        },
    );
}

pub fn show_task_error_toast(store: AppStore, general: &TaskSettingsGeneral, error: &str) {
    if error.is_empty() {
        return;
    }
    if !headless()
        && general.disable_notifications_on_fullscreen
        && sharex_tools::inspect_window::is_active_window_fullscreen()
    {
        return;
    }
    let title = format!("ShareX - {}", tr(m::TaskManager_task_UploadCompleted_Error));
    show_toast_session(
        store,
        ToastSession {
            title,
            text: error.to_owned(),
            url: None,
            file_path: None,
            preview: None,
            image: None,
            is_error: true,
            left_click: ToastClickAction::CloseNotification,
            right_click: ToastClickAction::CloseNotification,
            middle_click: ToastClickAction::CloseNotification,
            buttons: Vec::new(),
            duration_secs: 5.0,
        },
    );
}

pub fn show_toast_session(store: AppStore, session: ToastSession) {
    let flow = store.flow;
    let gen_id = flow.toast_gen.get_untracked().wrapping_add(1);
    flow.toast_gen.set(gen_id);
    if !headless() {
        let t_copy = session.title.clone();
        let b_copy = session.text.clone();
        #[cfg(target_os = "linux")]
        let _ = std::process::Command::new("notify-send")
            .arg(&t_copy)
            .arg(&b_copy)
            .spawn();
    }
    flow.toast_slot.set(Some(session.clone()));
    flow.toast_rev.update(|n| *n += 1);
    flow.toast_open.set(true);

    if !headless() && session.duration_secs > 0.0 {
        let secs = session.duration_secs.clamp(1.0, 60.0);
        spawn(async move {
            timer(Duration::from_secs_f32(secs)).await;
            if flow.toast_gen.get_untracked() == gen_id && !flow.toast_hovered.get_untracked() {
                flow.toast_open.set(false);
                flow.toast_slot.set(None);
            }
        });
    }
}

pub fn toast_notification_window(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let flow = store.flow;
    let mut attrs = WindowAttributes::default();
    attrs.level = Some(WindowLevel::Floating);
    attrs.resizable = Some(false);
    app_window()
        .id("toast-notification")
        .kind(WindowKind::Popup)
        .title(move || {
            let _ = flow.toast_rev.get();
            flow.toast_slot
                .with_untracked(|s| s.as_ref().map(|x| x.title.clone()))
                .unwrap_or_else(|| {
                    format!(
                        "ShareX - {}",
                        tr(m::TaskManager_task_UploadCompleted_ShareX___Task_completed)
                    )
                })
        })
        .default_size(size(px(380.0), px(150.0)))
        .attributes(attrs)
        .open(move || flow.toast_open.get())
        .on_close_press(move |_| flow.close_toast())
        .content(move || {
            let _ = flow.toast_rev.get();
            let Some(session) = flow.toast_slot.get_untracked() else {
                return view().flex_1();
            };
            let sess_left = session.clone();
            let sess_right = session.clone();
            let title = session.title.clone();
            let body = session.text.clone();
            let preview = session.preview.clone();
            let is_err = session.is_error;
            let has_buttons = !session.buttons.is_empty();

            let sess_actions = session.clone();
            view()
                .flex_1()
                .p(px(12.0))
                .gap(px(8.0))
                .bg(move || t.bg_main())
                .border_1()
                .border_color(move || if is_err { danger_color(t) } else { t.accent_border() })
                .on_mouse_enter(move |_: &MouseEvent| flow.toast_hovered.set(true))
                .on_mouse_leave(move |_: &MouseEvent| flow.toast_hovered.set(false))
                .on_press(move |_: &PressEvent| {
                    run_toast_action(store, sess_left.left_click, &sess_left, true);
                })
                .on_context_menu(move |_: &ContextMenuEvent| {
                    run_toast_action(store, sess_right.right_click, &sess_right, true);
                })
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(10.0))
                        .child(if let Some((src, _, _)) = preview {
                            nsh_image(src)
                                .w(px(64.0))
                                .h(px(64.0))
                                .rounded(px(6.0))
                                .into_element()
                        } else {
                            view()
                                .size(px(36.0))
                                .rounded(px(8.0))
                                .bg(move || if is_err { danger_color(t) } else { t.accent() })
                                .items_center()
                                .justify_center()
                                .child(
                                    view()
                                        .text_color(move || t.accent_fg())
                                        .child(icon(
                                            if is_err { i::WARNING } else { i::CIRCLE_CHECK },
                                            18.0,
                                        )),
                                )
                                .into_element()
                        })
                        .child(
                            view()
                                .flex_1()
                                .min_w(px(0.0))
                                .gap(px(3.0))
                                .child(
                                    text(title)
                                        .text_size(px(13.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(move || t.text()),
                                )
                                .child(
                                    text(body)
                                        .text_size(px(12.0))
                                        .text_color(move || t.text_secondary()),
                                ),
                        )
                        .child(
                            button()
                                .on_press(move || flow.close_toast())
                                .size(px(24.0))
                                .rounded(px(4.0))
                                .items_center()
                                .justify_center()
                                .child(
                                    view()
                                        .text_color(move || t.text_secondary())
                                        .child(icon(i::CLOSE, 12.0)),
                                ),
                        ),
                )
                .child(when(
                    move || has_buttons,
                    move || {
                        let mut bar = view().flex_row().gap(px(4.0));
                        for btn_cfg in &sess_actions.buttons {
                            let act = btn_cfg.action;
                            let dismiss = btn_cfg.dismiss_notification;
                            let sess_btn = sess_actions.clone();
                            let tip_text = btn_cfg
                                .label
                                .clone()
                                .filter(|s| !s.is_empty())
                                .unwrap_or_else(|| {
                                    enum_description("ToastClickAction", act.name()).to_owned()
                                });
                            bar = bar.child(
                                button()
                                    .on_press(move || {
                                        run_toast_action(store, act, &sess_btn, dismiss)
                                    })
                                    .px(px(6.0))
                                    .py(px(4.0))
                                    .rounded(px(4.0))
                                    .bg(move || t.control_bg())
                                    .border_1()
                                    .border_color(move || t.control_border())
                                    .flex_row()
                                    .items_center()
                                    .gap(px(4.0))
                                    .child(
                                        view()
                                            .text_color(move || t.text())
                                            .child(icon(action_icon(act), 12.0)),
                                    )
                                    .child(
                                        text(tip_text)
                                            .text_size(px(11.0))
                                            .text_color(move || t.text()),
                                    ),
                            );
                        }
                        bar
                    },
                ))
        })
}

// =============================================================================
// 4. Debug log window (`debug_log_window.rs`)
// =============================================================================

pub fn open_debug_log_window(store: AppStore) {
    store.active_flyout.set(None);
    let q = store.quick;
    let rev = q.debug_log_rev.get_untracked().wrapping_add(1);
    q.debug_log_rev.set(rev);
    q.debug_log_confirm_upload.set(false);
    q.debug_log_open.set(true);
}

struct LogSubscription(u64);

impl Drop for LogSubscription {
    fn drop(&mut self) {
        sharex_core::debug_log::get().unsubscribe(self.0);
    }
}

pub fn debug_log_window(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let q = store.quick;
    // The flyout is destroyed on click. Own the listener in the window instead.
    effect(move || {
        if !q.debug_log_open.get() {
            return;
        }
        let rev = q.debug_log_rev.get();
        let (tx, rx) = std::sync::mpsc::channel::<String>();
        let (initial, sub_id) = {
            let mut log = sharex_core::debug_log::get();
            // Listener runs inside the logger and must not log.
            log.subscribe(Box::new(move |line| {
                let _ = tx.send(line.to_owned());
            }))
        };
        q.debug_log_text.set(initial);

        // Live-append new debug log lines while this window instance stays open.
        let subscription = LogSubscription(sub_id);
        spawn(async move {
            let _subscription = subscription;
            loop {
                if !q.debug_log_open.get_untracked() || q.debug_log_rev.get_untracked() != rev {
                    break;
                }
                let mut batch = String::new();
                while let Ok(line) = rx.try_recv() {
                    batch.push_str(&line);
                }
                if !batch.is_empty() {
                    q.debug_log_text.update(|text| text.push_str(&batch));
                }
                timer(Duration::from_millis(100)).await;
            }

        });
    });
    let mut attrs = WindowAttributes::default();
    attrs.min_size = Some(Some(size(px(600.0), px(420.0))));
    app_window()
        .id("debug-log")
        .title(move || { let _ = store.theme.language.get(); tr(m::DebugLogWindow_Title) })
        .default_size(size(px(850.0), px(600.0)))
        .default_position(WindowPosition::Center)
        .attributes(attrs)
        .open(move || q.debug_log_open.get())
        .on_close_press(move |_| {
            q.debug_log_confirm_upload.set(false);
            q.debug_log_open.set(false);
        })
        .content(move || {
            let _ = q.debug_log_rev.get();
            let log_file = sharex_core::debug_log::get()
                .file_path()
                .map(PathBuf::from);
            let has_log_file = log_file.is_some();
            let startup_path = sharex_core::paths::application_folder();
            let startup_label = crate::debug_menu::display_folder(&startup_path);
            let log_scroll = nsh_core::element::element_ref();
            let log_input = nsh_core::element::element_ref();
            let log_selection = signal((0u32, 0u32));
            let dbl_click = stored(std::cell::RefCell::new(
                crate::debug_menu::DoubleClickDetector::default(),
            ));

            effect(move || {
                let end = q.debug_log_text.with(|s| s.encode_utf16().count() as u32);
                let scroll_ref = log_scroll;
                nsh_core::element::after_render(move || {
                    log_input.set_selection(end, end);
                    scroll_ref.scroll_to_end(false);
                });
            });

            let top_bar = view()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(8.0))
                .child(flow_action_button(
                    t,
                    tr(m::DebugLogWindow_LoadedAssemblies),
                    ActionVariant::Secondary,
                    true,
                    crate::debug_menu::log_loaded_assemblies,
                ))
                .child(flow_action_button(
                    t,
                    tr(m::DebugLogWindow_CopyAll),
                    ActionVariant::Secondary,
                    true,
                    move || {
                        let raw = q.debug_log_text.get_untracked();
                        if let Some(trimmed) = crate::debug_menu::copy_all_payload(&raw) {
                            copy_text(store, trimmed.to_owned(), "debug log");
                        }
                    },
                ))
                .child({
                    let lf = log_file.clone();
                    flow_action_button(
                        t,
                        tr(m::DebugLogWindow_OpenLogFile),
                        ActionVariant::Secondary,
                        has_log_file,
                        move || {
                            if !headless()
                                && let Some(path) = lf.as_ref()
                            {
                                sharex_core::shell::open_path(path);
                            }
                        },
                    )
                })
                .child(view().flex_1())
                .child(when(
                    move || !store.uploads_disabled(),
                    move || {
                        flow_action_button(
                            t,
                            tr(m::DebugLogWindow_UploadLog),
                            ActionVariant::Primary,
                            true,
                            move || {
                                if !store.ensure_upload_allowed() {
                                    return;
                                }
                                if !q.debug_log_text.get_untracked().is_empty() {
                                    q.debug_log_confirm_upload.set(true);
                                }
                            },
                        )
                    },
                ));

            nsh_core::element::on_key("escape", move |_| {
                if q.debug_log_confirm_upload.get_untracked() {
                    q.debug_log_confirm_upload.set(false);
                } else {
                    q.debug_log_open.set(false);
                }
            });

            view()
                .flex_1()
                .p(px(16.0))
                .gap(px(10.0))
                .bg(move || t.bg_main())
                .text_color(move || t.text())
                .child(top_bar)
                .child(when(
                    move || q.debug_log_confirm_upload.get(),
                    move || {
                        card(t)
                            .gap(px(8.0))
                            .child(
                                text(tr(m::DebugLogWindow_UploadPrompt))
                                    .text_size(px(14.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(move || t.text()),
                            )
                            .child(
                                text(tr(m::MainForm_UploadDebugLogWarning))
                                    .text_size(px(12.0))
                                    .text_color(move || t.text_secondary()),
                            )
                            .child(
                                view()
                                    .flex_row()
                                    .justify_end()
                                    .gap(px(8.0))
                                    .child(flow_action_button(
                                        t,
                                        tr(m::DebugLogWindow_Cancel),
                                        ActionVariant::Secondary,
                                        true,
                                        move || q.debug_log_confirm_upload.set(false),
                                    ))
                                    .child(flow_action_button(
                                        t,
                                        tr(m::DebugLogWindow_Upload),
                                        ActionVariant::Primary,
                                        true,
                                        move || {
                                            crate::debug_menu::confirm_debug_log_upload(store);
                                        },
                                    )),
                            )
                    },
                ))
                .child(
                    card(t)
                        .flex_1()
                        .min_h(px(0.0))
                        .on_mouse_up(move |e: &MouseEvent| {
                            if e.button != Some(MouseButton::Left) {
                                return;
                            }
                            let is_double = dbl_click.with(|cell| {
                                cell.borrow_mut().record_left_up(
                                    std::time::Instant::now(),
                                    e.page_position.x.0,
                                    e.page_position.y.0,
                                )
                            });
                            if !is_double {
                                return;
                            }
                            let raw = q.debug_log_text.get_untracked();
                            let byte_off = crate::debug_menu::utf16_offset_to_byte(
                                &raw,
                                log_selection.get_untracked().0,
                            );
                            if let Some(url) = crate::debug_menu::url_at(&raw, byte_off)
                                && !headless()
                            {
                                sharex_core::shell::open_url(url);
                            }
                        })
                        .child(
                            scroll()
                                .element_ref(&log_scroll)
                                .flex_1()
                                .child(
                                    input()
                                        .element_ref(&log_input)
                                        .test_id("debug-log-body")
                                        .multiline(true)
                                        .readonly(true)
                                        .value(move || q.debug_log_text.get())
                                        .on_selection_change(
                                            move |sel: &nsh_core::element::Selection| {
                                                log_selection.set((sel.start, sel.end));
                                            },
                                        )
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
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            text(tr(m::DebugLogWindow_StartupPath))
                                .text_size(px(12.0))
                                .text_color(move || t.text_secondary()),
                        )
                        .child(
                            button()
                                .on_press(move || {
                                    if !headless() {
                                        sharex_core::shell::open_path(&startup_path);
                                    }
                                })
                                .px_0()
                                .py_0()
                                .child(
                                    text(startup_label)
                                        .text_size(px(12.0))
                                        .text_color(move || t.accent()),
                                ),
                        ),
                )
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn response_formatters_and_error_extraction_work() {
        let mut res = UploadResult::default();
        res.url = "https://example.com/a.png".to_owned();
        res.shortened_url = "https://sho.rt/a".to_owned();
        res.response = r#"{"ok":true}"#.to_owned();
        assert!(build_result_text(&res).contains("https://example.com/a.png"));
        assert!(build_result_text(&res).contains("https://sho.rt/a"));
        assert_eq!(raw_response_text(&res), r#"{"ok":true}"#);
        assert!(format_json(r#"{"a":1}"#).unwrap().contains('\n'));
        assert!(format_json("not json").is_err());
        assert_eq!(
            format_xml("<root><item>1</item></root>").unwrap(),
            "<root>\n  <item>1\n  </item>\n</root>"
        );
        assert!(format_xml("plain").is_err());

        let mut err_res = UploadResult::default();
        err_res.errors.push("HTTP 500".to_owned());
        let entry = crate::store::CaptureEntry {
            id: 1,
            label: "fail.png".to_owned(),
            dimensions: String::new(),
            status: "Error".to_owned(),
            task_status: sharex_core::TaskStatus::Failed,
            path: None,
            url: None,
            shortened_url: None,
            thumbnail_url: None,
            deletion_url: None,
            thumbnail_file: None,
            error: Some("fallback".to_owned()),
            host: "Imgur".to_owned(),
            data_kind: sharex_uploaders::DataKind::Image,
            started: chrono::Local::now(),
            progress: None,
            upload_cancel: None,
            downloading: false,
            upload_result: Some(err_res),
            image_preview: None,
        };
        assert_eq!(task_errors_text(&entry).as_deref(), Some("HTTP 500"));
    }

    /// `FileHelpers.OpenFile`: a file that is gone gets a "ShareX" window saying so, a file that is there opens.
    #[test]
    fn opening_a_missing_file_says_so_and_an_existing_one_opens() {
        use std::sync::Mutex;

        type SeenEntry = (bool, Option<(String, String)>);
        static SEEN: Mutex<Vec<SeenEntry>> = Mutex::new(Vec::new());

        #[component]
        fn OpenProbe() -> impl IntoElement {
            let store = AppStore::with_history(false);
            let dir = std::env::temp_dir().join(format!("sharex-open-file-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let there = dir.join("there.txt");
            std::fs::write(&there, "x").unwrap();
            let gone = dir.join("gone.txt");
            let mut seen = Vec::new();
            for path in [&there, &gone] {
                let opened = open_existing_file(store, path);
                let window = store.flow.error_slot.get_untracked().map(|e| (e.title, e.message));
                seen.push((opened, window));
                store.flow.error_slot.set(None);
            }
            let _ = std::fs::remove_dir_all(&dir);
            *SEEN.lock().unwrap() = seen;
            text("open-probe-ready")
        }

        crate::store_settings::set_headless_for_tests(true);
        let mut app = nsh_testing::Headless::start(nsh_engine::EngineConfig::new(nsh_engine::Root::of::<OpenProbe>())).unwrap();
        app.wait_for("open-probe-ready").unwrap();
        drop(app);
        let seen = SEEN.lock().unwrap().clone();
        assert_eq!(seen[0], (true, None));
        assert!(!seen[1].0);
        let (title, message) = seen[1].1.clone().expect("a window says the file is gone");
        assert_eq!(title, "ShareX");
        assert!(message.starts_with("File does not exist:\n"), "{message}");
        assert!(message.ends_with("gone.txt"), "{message}");
    }
}
