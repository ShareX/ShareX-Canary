//! FTP / FTPS / SFTP cards (`destination_ftp_view.rs`) (#2009): shared by Destination settings
//! and Destination instances, preserving enablement gates, password masking, HTTP URL preview,
//! SSH known-hosts precheck, and sealed-secret connection tests.

#[allow(unused_imports)]
use crate::file_dialog_compat::{OpenDialog, SaveDialog, pick_paths, pick_save_path};
use std::{path::PathBuf, sync::Arc};

use nsh_base::input;
use nsh_core::{geometry::px, prelude::*};
use serde_json::{Map, Value};
use sharex_l10n::{main as m, tr};
use sharex_nsh_ui::{
    ActionVariant, Rgba8Ext, ShareXTheme, action_button, card, choice_chip, section_heading,
    setting_toggle_row,
};
use sharex_uploaders::{
    config::UploadersConfig,
    ftp::{BrowserProtocol, FtpAccount, FtpProtocol, FtpsEncryption},
    instance_secrets::SEALED_MARKER,
    instances::DestinationInstance,
    oauth::secrets::SecretStore,
    remote::{self, ConnectionTest, TransferOptions},
};

use crate::{
    destination_form::format_label,
    settings_task::{format_number, hint_text, text_box},
    store_settings::headless,
};

pub(crate) const UPLOADER_ID: &str = "FTP";
const EXAMPLE_FILE_NAME: &str = "example.png";
const MAX_RESULT_CHARS: usize = 240;

pub(crate) fn is_ftp(uploader: &str) -> bool {
    uploader.eq_ignore_ascii_case(UPLOADER_ID)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FtpCombo {
    Protocol,
    BrowserProtocol,
    Encryption,
}

impl FtpCombo {
    pub(crate) fn key(self) -> &'static str {
        match self {
            FtpCombo::Protocol => "Protocol",
            FtpCombo::BrowserProtocol => "BrowserProtocol",
            FtpCombo::Encryption => "FTPSEncryption",
        }
    }

    pub(crate) fn names(self) -> Vec<&'static str> {
        match self {
            FtpCombo::Protocol => FtpProtocol::ALL.iter().map(|v| v.name()).collect(),
            FtpCombo::BrowserProtocol => BrowserProtocol::ALL.iter().map(|v| v.name()).collect(),
            FtpCombo::Encryption => FtpsEncryption::ALL.iter().map(|v| v.name()).collect(),
        }
    }

    fn type_name(self) -> &'static str {
        match self {
            FtpCombo::Protocol => "FTPProtocol",
            FtpCombo::BrowserProtocol => "BrowserProtocol",
            FtpCombo::Encryption => "FTPSEncryption",
        }
    }

    pub(crate) fn labels(self) -> Vec<(&'static str, String)> {
        self.names()
            .into_iter()
            .map(|n| {
                (
                    n,
                    sharex_l10n::enum_description(self.type_name(), n, n).to_owned(),
                )
            })
            .collect()
    }
}

pub(crate) fn protocol_of(text: &str) -> FtpProtocol {
    FtpProtocol::from_name(text).unwrap_or_default()
}

fn defaults() -> Map<String, Value> {
    let mut map = match serde_json::to_value(FtpAccount::default()) {
        Ok(Value::Object(map)) => map,
        _ => Map::new(),
    };
    map.entry("FTPSAcceptInvalidCertificate")
        .or_insert(Value::Bool(false));
    map
}

/// Flattens a `FTPAccountList` of one account object into a flat account JSON with absent defaults seeded.
pub(crate) fn flatten(settings: &Value) -> Option<(Value, Vec<(String, Value)>)> {
    let list = settings.get("FTPAccountList")?.as_array()?;
    let [account] = list.as_slice() else {
        return None;
    };
    let mut flat = account.as_object()?.clone();
    let mut added = Vec::new();
    for (key, value) in defaults() {
        if !flat.contains_key(&key) {
            flat.insert(key.clone(), value.clone());
            added.push((key, value));
        }
    }
    Some((Value::Object(flat), added))
}

/// Wraps a flat edited FTP account back into the enclosing instance `settings`.
pub(crate) fn wrap(outer: &Value, account: Value) -> Value {
    let mut out = outer.clone();
    if let Some(slot) = out.get_mut("FTPAccountList").and_then(|l| l.get_mut(0)) {
        *slot = account;
    }
    out
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct PreviewInputs {
    pub host: String,
    pub sub_folder: String,
    pub http_home: String,
    pub browser_protocol: String,
    pub auto_add_sub_folder: bool,
    pub no_extension: bool,
}

impl PreviewInputs {
    pub(crate) fn read(obj: &Value) -> Self {
        let s = |k: &str| {
            obj.get(k)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned()
        };
        let b = |k: &str| obj.get(k).and_then(Value::as_bool).unwrap_or(false);
        Self {
            host: s("Host"),
            sub_folder: s("SubFolderPath"),
            http_home: s("HttpHomePath"),
            browser_protocol: s("BrowserProtocol"),
            auto_add_sub_folder: b("HttpHomePathAutoAddSubFolderPath"),
            no_extension: b("HttpHomePathNoExtension"),
        }
    }

    pub(crate) fn url(&self) -> String {
        let account = FtpAccount {
            host: Some(self.host.clone()),
            sub_folder_path: Some(self.sub_folder.clone()),
            http_home_path: Some(self.http_home.clone()),
            browser_protocol: BrowserProtocol::from_name(&self.browser_protocol)
                .unwrap_or_default(),
            http_home_path_auto_add_sub_folder_path: self.auto_add_sub_folder,
            http_home_path_no_extension: self.no_extension,
            ..FtpAccount::default()
        };
        account
            .uri_path(EXAMPLE_FILE_NAME, None)
            .unwrap_or_default()
    }
}

pub(crate) fn sealed_secret_dropped(edited: &Value, saved: &Value) -> bool {
    let marker = |v: &Value, key: &str| {
        v.pointer("/FTPAccountList/0")
            .and_then(|a| a.get(key))
            .and_then(Value::as_str)
            == Some(SEALED_MARKER)
    };
    ["Password", "Passphrase"]
        .iter()
        .any(|k| marker(edited, k) && !marker(saved, k))
}

pub(crate) struct TestRequest {
    pub account: FtpAccount,
    pub candidate: DestinationInstance,
    pub base: UploadersConfig,
    pub known_hosts: Option<PathBuf>,
}

impl TestRequest {
    pub(crate) fn new(
        stored: &DestinationInstance,
        edited: Value,
        base: UploadersConfig,
        known_hosts: Option<PathBuf>,
    ) -> Result<Self, String> {
        let account = remote::instance_account(&edited)
            .ok_or_else(|| tr(m::DestinationSettingsFtp_InvalidAccount).to_string())?;
        let mut candidate = stored.clone();
        candidate.settings = edited;
        Ok(Self {
            account,
            candidate,
            base,
            known_hosts,
        })
    }
}

fn has_text(value: &Option<String>) -> bool {
    value.as_deref().is_some_and(|s| !s.trim().is_empty())
}

pub(crate) fn credentials_used(account: &FtpAccount) -> (bool, bool) {
    match account.protocol {
        FtpProtocol::SFTP => (!has_text(&account.keypath), true),
        _ => (true, false),
    }
}

pub(crate) fn needs_store(account: &FtpAccount) -> bool {
    let (pw, pp) = credentials_used(account);
    (pw && account.password.as_deref() == Some(SEALED_MARKER))
        || (pp && account.passphrase.as_deref() == Some(SEALED_MARKER))
}

pub(crate) fn precheck(account: &FtpAccount, known_hosts: &Option<PathBuf>) -> Result<(), String> {
    if account.protocol == FtpProtocol::SFTP && known_hosts.is_none() {
        return Err(tr(m::DestinationSettingsFtp_NoKnownHosts).to_string());
    }
    Ok(())
}

pub(crate) fn resolve_secrets(
    edited: &FtpAccount,
    hydrated: Option<&FtpAccount>,
) -> Result<FtpAccount, String> {
    let mut out = edited.clone();
    let (pw, pp) = credentials_used(edited);
    for (own, restored, used) in [
        (
            &mut out.password,
            hydrated.and_then(|h| h.password.as_deref()),
            pw,
        ),
        (
            &mut out.passphrase,
            hydrated.and_then(|h| h.passphrase.as_deref()),
            pp,
        ),
    ] {
        if !used {
            if own.as_deref() == Some(SEALED_MARKER) {
                *own = None;
            }
            continue;
        }
        if own.as_deref() == Some(SEALED_MARKER) {
            match restored.filter(|r| !r.is_empty() && *r != SEALED_MARKER) {
                Some(secret) => *own = Some(secret.to_string()),
                None => return Err(tr(m::DestinationSettingsFtp_SecretNeedsApply).to_string()),
            }
        }
    }
    Ok(out)
}

fn hydrate(request: &TestRequest, store: &dyn SecretStore) -> Result<FtpAccount, String> {
    let (config, _) =
        sharex_uploaders::instance_secrets::try_apply_instance_to_config_with_secrets(
            &request.base,
            &request.candidate,
            Some(store),
        )?;
    remote::selected_account(&config)
        .cloned()
        .ok_or_else(|| tr(m::DestinationSettingsFtp_InvalidAccount).to_string())
}

pub(crate) fn account_for_test(
    request: &TestRequest,
    store: &dyn SecretStore,
) -> Result<FtpAccount, String> {
    precheck(&request.account, &request.known_hosts)?;
    let hydrated = if needs_store(&request.account) {
        Some(hydrate(request, store)?)
    } else {
        None
    };
    resolve_secrets(&request.account, hydrated.as_ref())
}

pub(crate) fn format_test_result(test: &ConnectionTest, secrets: &[&str]) -> String {
    let mut line = test.message.clone();
    if let Some(key) = &test.host_key {
        let status = if key.newly_trusted {
            tr(m::DestinationSettingsFtp_HostKeyRemembered)
        } else {
            tr(m::DestinationSettingsFtp_HostKeyMatches)
        };
        line = format!("{line} {}", status.replace("{0}", &key.fingerprint));
    }
    for secret in secrets.iter().filter(|s| s.len() >= 3) {
        line = line.replace(secret, "***");
    }
    let line: String = line.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() > MAX_RESULT_CHARS {
        let cut: String = line.chars().take(MAX_RESULT_CHARS).collect();
        return format!("{cut}...");
    }
    line
}

pub(crate) fn run_test(
    request: TestRequest,
    store: &dyn SecretStore,
    cancel: Arc<std::sync::atomic::AtomicBool>,
) -> (bool, String) {
    let account = match account_for_test(&request, store) {
        Ok(a) => a,
        Err(e) => return (false, e),
    };
    let job = sharex_uploaders::Job {
        cancel,
        known_hosts: request.known_hosts.clone(),
        ..Default::default()
    };
    let options = TransferOptions {
        known_hosts: request.known_hosts.clone(),
        ..TransferOptions::default()
    };
    let result = remote::test_connection(&job, &account, &options);
    let secrets: Vec<&str> = [&account.password, &account.passphrase]
        .into_iter()
        .flatten()
        .map(String::as_str)
        .collect();
    (result.ok, format_test_result(&result, &secrets))
}

fn ftp_row(t: ShareXTheme, label: impl Into<SharedString>, right: impl IntoElement) -> View {
    view()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_3()
        .child(
            view().w(px(210.0)).flex_shrink_0().child(
                text(label.into())
                    .text_size(px(13.0))
                    .text_color(move || t.text()),
            ),
        )
        .child(view().flex_1().flex_row().justify_end().child(right))
}

/// Optional connection-testing state wired when rendered inside Destination instances or FTP accounts.
#[derive(Clone)]
pub(crate) struct FtpTestHook {
    pub running: Signal<bool>,
    pub result: Signal<Option<(bool, String)>>,
    pub on_test: Arc<dyn Fn() + Send + Sync>,
}

/// Renders the three FTP / FTPS / SFTP cards over an account JSON object signal `acc`.
pub(crate) fn ftp_account_cards(
    t: ShareXTheme,
    acc: crate::store_settings::LocalSlot<Value>,
    on_edit: impl Fn(&Value) + Copy + 'static,
    test_hook: Option<FtpTestHook>,
) -> View {
    let write_val = move |key: &'static str, v: Value| {
        let mut next = None;
        acc.update(|obj| {
            if let Some(map) = obj.as_object_mut() {
                map.insert(key.into(), v);
            }
            next = Some(obj.clone());
        });
        if let Some(val) = next {
            on_edit(&val);
        }
    };

    let read_str = move |key: &'static str| {
        acc.with(|o| {
            o.get(key)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned()
        })
    };
    let read_bool =
        move |key: &'static str| acc.with(|o| o.get(key).and_then(Value::as_bool).unwrap_or(false));
    let protocol = move || protocol_of(&read_str("Protocol"));

    let combo_row = move |kind: FtpCombo, gate: fn(FtpProtocol) -> bool| {
        let key = kind.key();
        let mut chips = view().flex_row().flex_wrap().gap_1().justify_end();
        for (raw, label) in kind.labels() {
            chips = chips.child(choice_chip(
                t,
                label,
                move || read_str(key).eq_ignore_ascii_case(raw),
                move || {
                    if gate(protocol()) {
                        write_val(key, Value::String(raw.into()));
                    }
                },
            ));
        }
        view()
            .opacity(move || if gate(protocol()) { 1.0_f32 } else { 0.45_f32 })
            .child(ftp_row(t, format_label(key), chips))
    };

    let text_field = move |key: &'static str, password: bool, gate: fn(FtpProtocol) -> bool| {
        let el = if password {
            input()
                .value(move || read_str(key))
                .on_change(move |v: &str| {
                    if gate(protocol()) {
                        write_val(key, Value::String(v.to_owned()));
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
                Some(300.0),
                move || read_str(key),
                move |v| {
                    if gate(protocol()) {
                        write_val(key, Value::String(v));
                    }
                },
            )
            .into_element()
        };
        view()
            .opacity(move || if gate(protocol()) { 1.0_f32 } else { 0.45_f32 })
            .child(ftp_row(t, format_label(key), el))
    };

    let browse_field = move |key: &'static str, gate: fn(FtpProtocol) -> bool| {
        let field = text_box(
            t,
            Some(220.0),
            move || read_str(key),
            move |v| {
                if gate(protocol()) {
                    write_val(key, Value::String(v));
                }
            },
        );
        let btn = action_button(t, "...", ActionVariant::Secondary, move || {
            if !gate(protocol()) || headless() {
                return;
            }
            let picked = pick_paths(OpenDialog::files());
            spawn(async move {
                if let Ok(Some(paths)) = picked.await
                    && let Some(p) = paths.into_iter().next()
                {
                    write_val(key, Value::String(p.to_string_lossy().into_owned()));
                }
            });
        });
        view()
            .opacity(move || if gate(protocol()) { 1.0_f32 } else { 0.45_f32 })
            .child(ftp_row(
                t,
                format_label(key),
                view()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(field)
                    .child(btn),
            ))
    };

    let port_field = {
        let draft =
            signal(format_number(acc.with_untracked(|o| {
                o.get("Port").and_then(Value::as_f64).unwrap_or(21.0)
            })));
        let box_el = text_box(
            t,
            Some(120.0),
            move || draft.get(),
            move |v| {
                draft.set(v.clone());
                if let Ok(n) = v.trim().parse::<i64>() {
                    write_val("Port", Value::from(n.clamp(1, 65535)));
                }
            },
        );
        ftp_row(t, format_label("Port"), box_el)
    };

    let check_field = move |key: &'static str, gate: fn(FtpProtocol) -> bool| {
        view()
            .opacity(move || if gate(protocol()) { 1.0_f32 } else { 0.45_f32 })
            .child(setting_toggle_row(
                t,
                format_label(key),
                move || read_bool(key),
                move |v| {
                    if gate(protocol()) {
                        write_val(key, Value::Bool(v));
                    }
                },
            ))
    };

    let mut ftp_card = card(t)
        .gap_2()
        .child(section_heading(t, "FTP"))
        .child(combo_row(FtpCombo::Protocol, |_| true))
        .child(text_field("Host", false, |_| true))
        .child(port_field)
        .child(text_field("Username", false, |_| true))
        .child(text_field("Password", true, |_| true))
        .child(check_field("IsActive", |p| p != FtpProtocol::SFTP))
        .child(text_field("SubFolderPath", false, |_| true))
        .child(combo_row(FtpCombo::BrowserProtocol, |_| true))
        .child(text_field("HttpHomePath", false, |_| true))
        .child(check_field("HttpHomePathAutoAddSubFolderPath", |_| true))
        .child(check_field("HttpHomePathNoExtension", |_| true))
        .child(ftp_row(
            t,
            format_label("PreviewHttpPath"),
            hint_text(t, move || acc.with(|o| PreviewInputs::read(o).url())),
        ));

    if let Some(hook) = test_hook {
        let on_test = hook.on_test.clone();
        ftp_card = ftp_card.child(
            view()
                .flex_row()
                .items_center()
                .gap_3()
                .child(action_button(
                    t,
                    move || {
                        if hook.running.get() {
                            tr(m::DestinationSettingsFtp_Testing)
                        } else {
                            tr(m::DestinationSettingsFtp_TestConnection)
                        }
                    },
                    ActionVariant::Secondary,
                    move || {
                        if !hook.running.get_untracked() {
                            on_test();
                        }
                    },
                ))
                .child(when(
                    move || hook.result.with(Option::is_some),
                    move || {
                        text(move || {
                            hook.result
                                .with(|r| r.as_ref().map(|(_, s)| s.clone()).unwrap_or_default())
                        })
                        .text_size(px(12.0))
                        .text_color(move || {
                            match hook.result.with(|r| r.as_ref().map(|(ok, _)| *ok)) {
                                Some(true) => t.palette().task_continue_border.to_hsla(),
                                Some(false) => t.palette().task_cancel_border.to_hsla(),
                                None => t.text_secondary(),
                            }
                        })
                    },
                )),
        );
    }

    let ftps_card = card(t)
        .gap_2()
        .child(section_heading(t, "FTPS"))
        .child(combo_row(FtpCombo::Encryption, |p| p == FtpProtocol::FTPS))
        .child(browse_field("FTPSCertificateLocation", |p| {
            p == FtpProtocol::FTPS
        }))
        .child(check_field("FTPSAcceptInvalidCertificate", |p| {
            p == FtpProtocol::FTPS
        }))
        .child(when(
            move || protocol() == FtpProtocol::FTPS && read_bool("FTPSAcceptInvalidCertificate"),
            move || {
                text(tr(m::DestinationSettingsFtp_AcceptInvalidWarning))
                    .text_size(px(12.0))
                    .text_color(move || t.palette().task_cancel_border.to_hsla())
            },
        ));

    let sftp_card = card(t)
        .gap_2()
        .child(section_heading(t, "SFTP"))
        .child(browse_field("Keypath", |p| p == FtpProtocol::SFTP))
        .child(text_field("Passphrase", true, |p| p == FtpProtocol::SFTP));

    view()
        .gap_3()
        .child(ftp_card)
        .child(ftps_card)
        .child(sftp_card)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use sharex_uploaders::oauth::secrets::MemorySecretStore;

    #[test]
    fn ftp_preview_follows_host_subfolder_and_http_home() {
        let obj = json!({
            "Host": "ftp.example.com",
            "SubFolderPath": "shots",
            "BrowserProtocol": "https",
            "HttpHomePathAutoAddSubFolderPath": true,
            "HttpHomePathNoExtension": false,
        });
        assert_eq!(
            PreviewInputs::read(&obj).url(),
            "https://example.com/shots/example.png"
        );
    }

    #[test]
    fn unapplied_identity_edit_does_not_receive_sealed_password() {
        let store = MemorySecretStore::new();
        let mut acc = FtpAccount::default();
        acc.protocol = FtpProtocol::FTP;
        acc.host = Some("example.com".into());
        acc.password = Some("hunter2-secret".into());
        let mut inst = DestinationInstance {
            id: "ftp-1".into(),
            name: "FTP 1".into(),
            uploader: "FTP".into(),
            accepts: Default::default(),
            settings: json!({ "FTPAccountList": [acc] }),
            secret_ref: None,
        };
        sharex_uploaders::instance_secrets::seal_instance(&store, &mut inst, None).unwrap();
        let mut edited = inst.settings.clone();
        edited["FTPAccountList"][0]["Host"] = json!("other.example.com");
        let req = TestRequest::new(&inst, edited, UploadersConfig::default(), None).unwrap();
        let err = account_for_test(&req, &store).unwrap_err();
        assert_eq!(err, tr(m::DestinationSettingsFtp_SecretNeedsApply));
    }
}
