//! Amazon S3 cards (`destination_s3_view.rs`) (#2009): shared between Destination settings and
//! Destination instances (Endpoints preset list filling Endpoint + Region, IAM/Console/Storage Class links,
//! Storage Class picker, Custom CNAME & Multipart Concurrency enablement, Remove File Extension On toggles,
//! and live S3 URL preview).

use nsh_base::{button, input};
use nsh_core::{geometry::px, prelude::*};
use serde_json::{Map, Value};
use sharex_nsh_ui::{
    ActionVariant, ShareXTheme, action_button, card, choice_chip, section_heading,
    setting_toggle_row,
};
use sharex_uploaders::{
    config::{AmazonS3Settings, AmazonS3StorageClass},
    s3::{S3_ENDPOINTS, s3_endpoint_for, s3_preview_url_at},
};

use crate::{
    destination_accounts::open_browser_url,
    destination_form::format_label,
    settings_task::{format_number, hint_text, text_box},
};

pub(crate) const UPLOADER_ID: &str = "AmazonS3";
pub(crate) const MIN_MULTIPART_CONCURRENCY: i64 = 1;
pub(crate) const MAX_MULTIPART_CONCURRENCY: i64 = 16;

const IAM_URL: &str = "https://console.aws.amazon.com/iam/home?#security_credential";
const S3_CONSOLE_URL: &str = "https://console.aws.amazon.com/s3/home";
const STORAGE_CLASSES_URL: &str = "https://aws.amazon.com/s3/storage-classes/";

const REMOVE_EXTENSION_KEYS: [(&str, &str); 3] = [
    ("RemoveExtensionImage", "Image"),
    ("RemoveExtensionVideo", "Video"),
    ("RemoveExtensionText", "Text"),
];

pub(crate) fn is_s3(uploader: &str) -> bool {
    uploader.eq_ignore_ascii_case(UPLOADER_ID)
}

pub(crate) fn clamp_concurrency(n: i64) -> i64 {
    n.clamp(MIN_MULTIPART_CONCURRENCY, MAX_MULTIPART_CONCURRENCY)
}

/// Seeds absent `AmazonS3Settings` keys with defaults for UI display, tracking added entries so untouched ones can be stripped.
pub(crate) fn seed(settings: &Value) -> (Value, Vec<(String, Value)>) {
    let mut seeded = settings.clone();
    let mut added = Vec::new();
    let defaults = serde_json::to_value(AmazonS3Settings::default()).unwrap_or(Value::Null);
    if let (Some(obj), Some(defaults)) = (seeded.as_object_mut(), defaults.as_object()) {
        for (key, value) in defaults {
            if !obj.contains_key(key) {
                obj.insert(key.clone(), value.clone());
                added.push((key.clone(), value.clone()));
            }
        }
    }
    if !seeded.is_object() {
        seeded = Value::Object(Map::new());
    }
    (seeded, added)
}

pub(crate) fn strip_seeded(settings: &mut Value, added: &[(String, Value)]) {
    if let Some(obj) = settings.as_object_mut() {
        for (key, default) in added {
            if obj.get(key) == Some(default) {
                obj.remove(key);
            }
        }
    }
}

pub(crate) fn endpoint_index(endpoint: &str) -> Option<usize> {
    let found = s3_endpoint_for(endpoint)?;
    S3_ENDPOINTS
        .iter()
        .position(|e| e.endpoint == found.endpoint)
}

pub(crate) fn preview_url_for(obj: &Value) -> String {
    let s = |k: &str| {
        obj.get(k)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    let b = |k: &str| obj.get(k).and_then(Value::as_bool).unwrap_or(false);
    let settings = AmazonS3Settings {
        endpoint: Some(s("Endpoint")),
        region: Some(s("Region")),
        bucket: Some(s("Bucket")),
        object_prefix: Some(s("ObjectPrefix")),
        custom_domain: Some(s("CustomDomain")),
        use_custom_cname: b("UseCustomCNAME"),
        use_path_style: b("UsePathStyle"),
        remove_extension_image: b("RemoveExtensionImage"),
        remove_extension_video: b("RemoveExtensionVideo"),
        remove_extension_text: b("RemoveExtensionText"),
        ..AmazonS3Settings::default()
    };
    s3_preview_url_at(&settings, chrono::Local::now())
}

fn s3_row(t: ShareXTheme, label: impl Into<SharedString>, right: impl IntoElement) -> View {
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
                .flex_row()
                .justify_end()
                .child(right),
        )
}

/// Renders the Amazon S3 `Settings` and `Advanced` cards over a settings object signal `s3`.
pub(crate) fn s3_cards(
    t: ShareXTheme,
    s3: crate::store_settings::LocalSlot<Value>,
    endpoint_choice: Signal<Option<usize>>,
    on_edit: impl Fn(&Value) + Copy + 'static,
) -> View {
    let write_key = move |key: &'static str, value: Value| {
        let mut snap = None;
        s3.update(|obj| {
            if let Some(map) = obj.as_object_mut() {
                map.insert(key.into(), value);
            }
            snap = Some(obj.clone());
        });
        if let Some(val) = snap {
            on_edit(&val);
        }
    };

    let read_str = move |key: &'static str| {
        s3.with(|o| {
            o.get(key)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned()
        })
    };
    let read_bool =
        move |key: &'static str| s3.with(|o| o.get(key).and_then(Value::as_bool).unwrap_or(false));

    let text_with_link = move |key: &'static str,
                               password: bool,
                               link: Option<(&'static str, &'static str)>,
                               enabled: fn(Value) -> bool| {
        let box_el = if password {
            input()
                .value(move || read_str(key))
                .on_change(move |v: &str| {
                    if s3.with_untracked(|o| enabled(o.clone())) {
                        write_key(key, Value::String(v.to_owned()));
                    }
                })
                .masked(true)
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
                Some(if link.is_some() { 260.0 } else { 300.0 }),
                move || read_str(key),
                move |v| {
                    if s3.with_untracked(|o| enabled(o.clone())) {
                        write_key(key, Value::String(v));
                    }
                },
            )
            .into_element()
        };
        let row_body = match link {
            Some((btn, url)) => view()
                .flex_row()
                .items_center()
                .gap_2()
                .child(box_el)
                .child(action_button(t, btn, ActionVariant::Secondary, move || {
                    open_browser_url(url)
                })),
            None => view().flex_row().child(box_el),
        };
        view()
            .opacity(move || {
                if s3.with(|o| enabled(o.clone())) {
                    1.0_f32
                } else {
                    0.45_f32
                }
            })
            .child(s3_row(t, format_label(key), row_body))
    };

    let endpoints_open = signal(false);
    let endpoints_row = {
        let current_label = move || {
            let idx = endpoint_choice
                .get()
                .or_else(|| endpoint_index(&read_str("Endpoint")));
            idx.and_then(|i| S3_ENDPOINTS.get(i))
                .map(|ep| ep.name)
                .unwrap_or_else(|| S3_ENDPOINTS.first().map_or("", |ep| ep.name))
        };
        view()
            .gap_1()
            .child(s3_row(
                t,
                format_label("Endpoints"),
                action_button(t, current_label, ActionVariant::Secondary, move || {
                    endpoints_open.set(!endpoints_open.get_untracked());
                }),
            ))
            .child(when(
                move || endpoints_open.get(),
                move || {
                    let mut items = view()
                        .flex_row()
                        .flex_wrap()
                        .gap_1()
                        .p_2()
                        .rounded(px(4.0))
                        .bg(move || t.bg_main());
                    for (idx, ep) in S3_ENDPOINTS.iter().enumerate() {
                        items = items.child(
                            button()
                                .on_press(move || {
                                    endpoint_choice.set(Some(idx));
                                    endpoints_open.set(false);
                                    let mut snap = None;
                                    s3.update(|obj| {
                                        if let Some(map) = obj.as_object_mut() {
                                            map.insert(
                                                "Endpoint".into(),
                                                Value::String(ep.endpoint.into()),
                                            );
                                            map.insert(
                                                "Region".into(),
                                                Value::String(ep.region.into()),
                                            );
                                        }
                                        snap = Some(obj.clone());
                                    });
                                    if let Some(val) = snap {
                                        on_edit(&val);
                                    }
                                })
                                .px_2()
                                .py_1()
                                .rounded(px(4.0))
                                .bg(move || t.control_bg())
                                .border_1()
                                .border_color(move || t.control_border())
                                .child(
                                    text(ep.name)
                                        .text_size(px(12.0))
                                        .text_color(move || t.text()),
                                ),
                        );
                    }
                    items
                },
            ))
    };

    let check_row = move |key: &'static str| {
        setting_toggle_row(
            t,
            format_label(key),
            move || read_bool(key),
            move |v| {
                write_key(key, Value::Bool(v));
            },
        )
    };

    let settings_card = card(t)
        .gap_2()
        .child(section_heading(t, "Settings"))
        .child(text_with_link(
            "AccessKeyID",
            false,
            Some(("...", IAM_URL)),
            |_| true,
        ))
        .child(text_with_link("SecretAccessKey", true, None, |_| true))
        .child(endpoints_row)
        .child(text_with_link("Endpoint", false, None, |_| true))
        .child(text_with_link("Region", false, None, |_| true))
        .child(text_with_link(
            "Bucket",
            false,
            Some(("...", S3_CONSOLE_URL)),
            |_| true,
        ))
        .child(text_with_link("ObjectPrefix", false, None, |_| true))
        .child(check_row("UseCustomCNAME"))
        .child(text_with_link("CustomDomain", false, None, |o| {
            o.get("UseCustomCNAME")
                .and_then(Value::as_bool)
                .unwrap_or(false)
        }))
        .child(s3_row(
            t,
            format_label("URLPreview"),
            hint_text(t, move || s3.with(|o| preview_url_for(o))),
        ));

    let storage_class_row = {
        let mut chips = view()
            .flex_1()
            .min_w_0()
            .flex_row()
            .flex_wrap()
            .gap_1()
            .justify_end();
        for class in AmazonS3StorageClass::ALL {
            let name = class.name();
            let label = sharex_l10n::enum_description("AmazonS3StorageClass", name, name);
            chips = chips.child(choice_chip(
                t,
                label,
                move || read_str("StorageClass").eq_ignore_ascii_case(name),
                move || write_key("StorageClass", Value::String(name.into())),
            ));
        }
        s3_row(
            t,
            format_label("StorageClass"),
            view()
                .flex_1()
                .min_w_0()
                .flex_row()
                .items_center()
                .gap_2()
                .child(chips)
                .child(view().flex_shrink_0().child(action_button(
                    t,
                    "?",
                    ActionVariant::Secondary,
                    || open_browser_url(STORAGE_CLASSES_URL),
                ))),
        )
    };

    let concurrency_row = {
        let draft = signal(format_number(s3.with_untracked(|o| {
            o.get("MultipartConcurrency")
                .and_then(Value::as_f64)
                .unwrap_or(4.0)
        })));
        let box_el = text_box(
            t,
            Some(120.0),
            move || draft.get(),
            move |v| {
                draft.set(v.clone());
                if s3.with_untracked(|o| {
                    o.get("UseMultipartUpload")
                        .and_then(Value::as_bool)
                        .unwrap_or(false)
                }) && let Ok(n) = v.trim().parse::<i64>()
                {
                    write_key("MultipartConcurrency", Value::from(clamp_concurrency(n)));
                }
            },
        );
        view()
            .opacity(move || {
                if read_bool("UseMultipartUpload") {
                    1.0_f32
                } else {
                    0.45_f32
                }
            })
            .child(s3_row(t, format_label("MultipartConcurrency"), box_el))
    };

    let remove_ext_row = {
        let mut row = view().flex_row().flex_wrap().gap_2();
        for (key, short_label) in REMOVE_EXTENSION_KEYS {
            row = row.child(choice_chip(
                t,
                format_label(short_label),
                move || read_bool(key),
                move || write_key(key, Value::Bool(!read_bool(key))),
            ));
        }
        s3_row(t, format_label("RemoveFileExtensionOn"), row)
    };

    let advanced_card = card(t)
        .gap_2()
        .child(section_heading(t, "Advanced"))
        .child(storage_class_row)
        .child(check_row("SignedPayload"))
        .child(check_row("UseMultipartUpload"))
        .child(concurrency_row)
        .child(check_row("SetPublicACL"))
        .child(check_row("UsePathStyle"))
        .child(remove_ext_row);

    view().gap_3().child(settings_card).child(advanced_card)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn s3_seed_and_preview_url_match_settings() {
        let raw = json!({
            "Endpoint": "s3.us-east-1.amazonaws.com",
            "Region": "us-east-1",
            "Bucket": "my-bucket",
            "ObjectPrefix": "shots/%y",
        });
        let (seeded, added) = seed(&raw);
        assert!(seeded.get("StorageClass").is_some());
        assert!(!added.is_empty());
        let mut stripped = seeded.clone();
        strip_seeded(&mut stripped, &added);
        assert!(stripped.get("StorageClass").is_none());
        let url = preview_url_for(&seeded);
        assert!(url.contains("my-bucket"));
        assert_eq!(clamp_concurrency(99), 16);
        assert_eq!(clamp_concurrency(0), 1);
    }
}
