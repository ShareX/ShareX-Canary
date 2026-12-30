//! Account cards for NSH Destination settings (`destination_accounts.rs`) (#2009):
//! sign-in, OAuth2 PKCE/code, OAuth1, token refresh, API key login, and account disconnect
//! backed directly by `sharex_uploaders` and `UploadersConfig`.

use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use nsh_base::input;
use nsh_core::{geometry::px, prelude::*};
use serde_json::Value;
use sharex_l10n::{tr, uploaders as s};
use sharex_nsh_ui::{ActionVariant, Rgba8Ext, ShareXTheme, action_button, card, section_heading};
use sharex_uploaders::{
    Job, UploadersConfig, api_keys, box_storage, file_hosts, image_hosts, imgur,
    instance_oauth::{self, PendingCode},
    legacy_secrets as legacy, mega,
    oauth::{OAuth2Info, OAuthInfo, OAuthUserInfo},
    onedrive, shorteners, text_hosts,
};

use crate::{
    destination_pages::{self as pages, Step},
    oauth_listener_window::OAuthListenerState,
    settings_task::{hint_text, text_box},
    store::AppStore,
    store_settings::{LocalSlot, headless, job_proxy},
};

const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(180);

/// A pending authorization that opened the browser and waits for a verification code.
#[derive(Clone)]
pub(crate) enum Pending {
    Code(Box<PendingCode>),
    Bitly(OAuth2Info),
    OAuth1(OAuthInfo),
}

/// Providers using the Open authorization page / Complete authorization code flow.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CodeProvider {
    Imgur,
    Gist,
    Dropbox,
    OneDrive,
    Box,
    Bitly,
}

impl CodeProvider {
    pub(crate) fn account<'a>(self, config: &'a mut UploadersConfig) -> &'a mut Option<OAuth2Info> {
        match self {
            Self::Imgur => &mut config.imgur_oauth2_info,
            Self::Gist => &mut config.gist_oauth2_info,
            Self::Dropbox => &mut config.dropbox_oauth2_info,
            Self::OneDrive => &mut config.onedrive_v2_oauth2_info,
            Self::Box => &mut config.box_oauth2_info,
            Self::Bitly => &mut config.bitly_oauth2_info,
        }
    }

    pub(crate) fn account_ref(self, config: &UploadersConfig) -> Option<&OAuth2Info> {
        match self {
            Self::Imgur => config.imgur_oauth2_info.as_ref(),
            Self::Gist => config.gist_oauth2_info.as_ref(),
            Self::Dropbox => config.dropbox_oauth2_info.as_ref(),
            Self::OneDrive => config.onedrive_v2_oauth2_info.as_ref(),
            Self::Box => config.box_oauth2_info.as_ref(),
            Self::Bitly => config.bitly_oauth2_info.as_ref(),
        }
    }

    fn uploader(self) -> &'static str {
        match self {
            Self::Imgur => "Imgur",
            Self::Gist => "Gist",
            Self::Dropbox => "Dropbox",
            Self::OneDrive => "OneDrive",
            Self::Box => "Box",
            Self::Bitly => "Bitly",
        }
    }

    fn oauth_prefix(self) -> &'static str {
        match self {
            Self::Imgur => "/ImgurOAuth2Info/",
            Self::Gist => "/GistOAuth2Info/",
            Self::Dropbox => "/DropboxOAuth2Info/",
            Self::OneDrive => "/OneDriveV2OAuth2Info/",
            Self::Box => "/BoxOAuth2Info/",
            Self::Bitly => "/BitlyOAuth2Info/",
        }
    }

    fn client(self) -> Option<(String, String)> {
        let pair = match self {
            Self::Imgur => api_keys::oauth2_client("Imgur"),
            Self::Gist => api_keys::oauth2_client("Gist"),
            Self::Dropbox => api_keys::oauth2_client("Dropbox"),
            Self::OneDrive => api_keys::oauth2_client("OneDrive"),
            Self::Box => api_keys::oauth2_client("Box"),
            Self::Bitly => api_keys::oauth2_client("Bitly"),
        };
        pair.map(|(id, secret)| (id.to_owned(), secret.to_owned()))
    }
}

/// Google uploaders authenticating via browser redirect listener (`OAuthListenerWindow`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GoogleProvider {
    Drive,
    YouTube,
    CloudStorage,
}

impl GoogleProvider {
    fn uploader(self) -> &'static str {
        match self {
            Self::Drive => "GoogleDrive",
            Self::YouTube => "YouTube",
            Self::CloudStorage => "GoogleCloudStorage",
        }
    }

    fn account(self, config: &UploadersConfig) -> (Option<&OAuth2Info>, Option<&OAuthUserInfo>) {
        match self {
            Self::Drive => (
                config.google_drive_oauth2_info.as_ref(),
                config.google_drive_user_info.as_ref(),
            ),
            Self::YouTube => (
                config.youtube_oauth2_info.as_ref(),
                config.youtube_user_info.as_ref(),
            ),
            Self::CloudStorage => (
                config.google_cloud_storage_oauth2_info.as_ref(),
                config.google_cloud_storage_user_info.as_ref(),
            ),
        }
    }

    fn set_account(
        self,
        config: &mut UploadersConfig,
        info: Option<OAuth2Info>,
        user: Option<OAuthUserInfo>,
    ) {
        match self {
            Self::Drive => {
                config.google_drive_oauth2_info = info;
                config.google_drive_user_info = user;
                config
                    .legacy_secrets
                    .forget_prefix("/GoogleDriveOAuth2Info/");
            }
            Self::YouTube => {
                config.youtube_oauth2_info = info;
                config.youtube_user_info = user;
                config.legacy_secrets.forget_prefix("/YouTubeOAuth2Info/");
            }
            Self::CloudStorage => {
                config.google_cloud_storage_oauth2_info = info;
                config.google_cloud_storage_user_info = user;
                config
                    .legacy_secrets
                    .forget_prefix("/GoogleCloudStorageOAuth2Info/");
            }
        }
    }

    fn client(self) -> Option<(String, String)> {
        api_keys::oauth2_client("Google").map(|(id, secret)| (id.to_owned(), secret.to_owned()))
    }
}

/// Remote folder navigation state shared between OneDrive and Box provider cards.
#[derive(Clone, Debug)]
pub(crate) struct RemoteFolderState {
    pub stack: Vec<RemoteFolderItem>,
    pub children: Vec<RemoteFolderItem>,
    pub selected: Option<usize>,
    pub status: String,
    pub loading: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RemoteFolderItem {
    pub id: String,
    pub name: String,
}

/// Cached lazy MEGA tree state.
#[derive(Clone, Debug, Default)]
pub(crate) struct MegaTreeState {
    pub nodes: HashMap<String, Vec<sharex_uploaders::config::MegaFolderInfo>>,
    pub expanded: HashMap<String, bool>,
    pub status: String,
    pub loading: bool,
}

/// Reactive Destination Settings UI state shared across `destination_settings`, `destination_accounts`, and `destination_providers`.
#[derive(Clone, Copy)]
pub(crate) struct DestUi {
    store: AppStore,
    pub config: LocalSlot<UploadersConfig>,
    pub fields: Signal<HashMap<(&'static str, &'static str), String>>,
    pub status: Signal<HashMap<&'static str, (String, Option<bool>)>>,
    pub pending: LocalSlot<HashMap<&'static str, Pending>>,
    pub requests: LocalSlot<HashMap<&'static str, (u64, Arc<AtomicBool>)>>,
    pub list_selected: Signal<HashMap<&'static str, Option<usize>>>,
    pub imgur_status: Signal<Option<String>>,
    pub remote_folders: LocalSlot<HashMap<&'static str, RemoteFolderState>>,
    pub mega_tree: LocalSlot<MegaTreeState>,
    pub s3_endpoint_choice: Signal<Option<usize>>,
    pub oauth_listener: OAuthListenerState,
}

impl DestUi {
    pub(crate) fn new(store: AppStore, initial: UploadersConfig) -> Self {
        Self {
            store,
            config: LocalSlot::new(initial),
            fields: signal(HashMap::new()),
            status: signal(HashMap::new()),
            pending: LocalSlot::new(HashMap::new()),
            requests: LocalSlot::new(HashMap::new()),
            list_selected: signal(HashMap::new()),
            imgur_status: signal(None),
            remote_folders: LocalSlot::new(HashMap::new()),
            mega_tree: LocalSlot::new(MegaTreeState::default()),
            s3_endpoint_choice: signal(None),
            oauth_listener: OAuthListenerState::new(),
        }
    }

    pub(crate) fn update_config(self, edit: impl FnOnce(&mut UploadersConfig)) {
        let mut snap = None;
        self.config.update(|cfg| {
            edit(cfg);
            snap = Some(cfg.clone());
        });
        if let Some(cfg) = snap {
            self.store.save_destination_uploaders(cfg);
        }
    }

    pub(crate) fn field(self, page: &'static str, key: &'static str) -> String {
        self.fields
            .with(|m| m.get(&(page, key)).cloned().unwrap_or_default())
    }

    pub(crate) fn set_field(self, page: &'static str, key: &'static str, value: String) {
        self.fields.update(|m| {
            m.insert((page, key), value);
        });
    }

    pub(crate) fn set_status(self, page: &'static str, text: impl Into<String>, ok: Option<bool>) {
        let msg = text.into();
        self.status.update(|m| {
            m.insert(page, (msg, ok));
        });
    }

    pub(crate) fn restart(self, page: &'static str) -> u64 {
        let mut gen_next = 1;
        self.requests.update(|m| {
            let entry = m.entry(page).or_default();
            entry.1.store(true, Ordering::Relaxed);
            gen_next = entry.0 + 1;
            *entry = (gen_next, Arc::default());
        });
        gen_next
    }

    pub(crate) fn cancel_flag(self, page: &'static str) -> Arc<AtomicBool> {
        self.requests
            .with_untracked(|m| m.get(page).map(|r| r.1.clone()).unwrap_or_default())
    }

    pub(crate) fn is_current(self, page: &'static str, generation: u64) -> bool {
        self.requests
            .with_untracked(|m| m.get(page).is_some_and(|r| r.0 == generation))
    }

    pub(crate) fn reset_provider_state(self, page: &'static str) {
        match page {
            "imgur" => {
                self.restart("imgur-albums");
                self.imgur_status.set(None);
            }
            "onedrive" => {
                self.restart("onedrive-folders");
                self.remote_folders.update(|m| {
                    m.remove("onedrive");
                });
            }
            "box" => {
                self.restart("box-folders");
                self.remote_folders.update(|m| {
                    m.remove("box");
                });
            }
            "mega" => {
                self.restart("mega-folders");
                self.mega_tree.set(MegaTreeState::default());
            }
            _ => {}
        }
    }

    pub(crate) fn forget(self, page: &'static str) {
        self.restart(page);
        self.pending.update(|m| {
            m.remove(page);
        });
        self.status.update(|m| {
            m.remove(page);
        });
        self.fields.update(|m| {
            m.remove(&(page, "code"));
        });
        self.reset_provider_state(page);
    }

    pub(crate) fn job(self, page: &'static str) -> Job {
        Job {
            proxy: job_proxy(),
            cancel: self.cancel_flag(page),
            ..Default::default()
        }
    }
}

pub(crate) fn open_browser_url(url: &str) {
    if !headless() {
        sharex_core::shell::open_url(url);
    }
}

fn connected_text(connected: bool) -> &'static str {
    tr(if connected {
        s::DestinationSettings_Connected
    } else {
        s::DestinationSettings_Not_connected
    })
}

type Report = (String, Option<bool>);

fn success(ok: bool, failure: sharex_l10n::Key) -> Report {
    (
        if ok {
            tr(s::DestinationSettings_Connected).into()
        } else {
            tr(failure).into()
        },
        Some(ok),
    )
}

fn failed(errors: Vec<String>, failure: sharex_l10n::Key) -> Report {
    let text = errors
        .iter()
        .find_map(|e| sanitize_status_text(e))
        .unwrap_or_else(|| tr(failure).into());
    (text, Some(false))
}

/// Strips raw HTTP bodies, credentials, query strings, and control chars from error lines.
pub(crate) fn sanitize_status_error(raw: &str, fallback: sharex_l10n::Key) -> String {
    sanitize_status_text(raw).unwrap_or_else(|| tr(fallback).into())
}

pub(crate) fn sanitize_status_text(raw: &str) -> Option<String> {
    const MAX_CHARS: usize = 200;
    let normalized = raw.replace("\r\n", "\n").replace('\r', "\n");
    let report_header = format!("{}\n", tr(s::Uploader_Error_message));
    let first_line = if let Some(rest) = normalized
        .strip_prefix(&report_header)
        .or_else(|| normalized.strip_prefix("Error message:\n"))
    {
        rest.split("\n\n")
            .next()
            .unwrap_or("")
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty())?
    } else {
        normalized.lines().map(str::trim).find(|l| !l.is_empty())?
    };

    if first_line.starts_with('<') || first_line.starts_with('{') || first_line.starts_with('[') {
        return None;
    }

    let without_urls = strip_urls_for_status(first_line);
    let lower = without_urls.to_ascii_lowercase();
    if [
        "oauth_signature=",
        "oauth_consumer_secret=",
        "oauth_token_secret=",
        "oauth_verifier=",
        "client_secret=",
        "access_token=",
        "refresh_token=",
    ]
    .iter()
    .any(|n| lower.contains(n))
    {
        return None;
    }
    let clean: String = without_urls
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let clean = clean.trim();
    if clean.is_empty() {
        return None;
    }
    if clean.chars().count() > MAX_CHARS {
        let mut cut: String = clean.chars().take(MAX_CHARS - 1).collect();
        cut.push('…');
        Some(cut)
    } else {
        Some(clean.to_string())
    }
}

fn strip_urls_for_status(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut cursor = 0;
    while let Some(rel) = line[cursor..].find("://") {
        let colon = cursor + rel;
        let scheme_start = line[cursor..colon]
            .rfind(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.')))
            .map_or(cursor, |idx| {
                cursor
                    + idx
                    + line[cursor + idx..]
                        .chars()
                        .next()
                        .map_or(1, char::len_utf8)
            });
        let scheme = &line[scheme_start..colon];
        if !scheme.starts_with(|c: char| c.is_ascii_alphabetic())
            || (scheme_start > 0
                && line[..scheme_start].ends_with(|c: char| c.is_ascii_alphanumeric()))
        {
            out.push_str(&line[cursor..colon + 3]);
            cursor = colon + 3;
            continue;
        }
        out.push_str(&line[cursor..colon + 3]);
        let body_start = colon + 3;
        let raw_end = line[body_start..]
            .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>' | ')' | ']'))
            .map_or(line.len(), |end| body_start + end);
        let raw_span = &line[body_start..raw_end];
        let trimmed = raw_span.trim_end_matches([':', ';', ',', '.']);
        let suffix = &raw_span[trimmed.len()..];
        let without_qf = trimmed.split(['?', '#']).next().unwrap_or("");
        let (authority, path) = match without_qf.find('/') {
            Some(slash) => (&without_qf[..slash], &without_qf[slash..]),
            None => (without_qf, ""),
        };
        let host = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
        out.push_str(host);
        out.push_str(path);
        out.push_str(suffix);
        cursor = raw_end;
    }
    out.push_str(&line[cursor..]);
    out
}

fn run_bg<T: Send + 'static>(
    ui: DestUi,
    page: &'static str,
    work: impl FnOnce(Job) -> T + Send + 'static,
    apply: impl FnOnce(T) -> Report + 'static,
) {
    let gen_id = ui.restart(page);
    let job = ui.job(page);
    let handle = blocking(move || work(job));
    spawn(async move {
        let outcome = handle.await;
        if !ui.is_current(page, gen_id) {
            return;
        }
        let (text, ok) = match outcome {
            Ok(result) => apply(result),
            Err(e) => (e.to_string(), Some(false)),
        };
        ui.set_status(page, text, ok);
    });
}

fn labeled_row(t: ShareXTheme, label: sharex_l10n::Key, right: impl IntoElement) -> View {
    view()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_3()
        .child(
            view().w(px(210.0)).flex_shrink_0().child(
                text(tr(label))
                    .text_size(px(13.0))
                    .text_color(move || t.text()),
            ),
        )
        .child(view().flex_1().flex_row().justify_end().child(right))
}

fn status_row(
    t: ShareXTheme,
    ui: DestUi,
    page: &'static str,
    computed: impl Fn(&UploadersConfig) -> Report + Copy + 'static,
) -> View {
    let status = move || {
        if let Some(report) = ui.status.with(|m| m.get(page).cloned()) {
            report
        } else {
            ui.config.with(computed)
        }
    };
    labeled_row(
        t,
        s::DestinationSettings_Status,
        text(move || status().0)
            .text_size(px(12.0))
            .text_color(move || match status().1 {
                Some(true) => t.palette().task_continue_border.to_hsla(),
                Some(false) => t.palette().task_cancel_border.to_hsla(),
                None => t.text_secondary(),
            }),
    )
}

fn own_input_row(
    t: ShareXTheme,
    ui: DestUi,
    page: &'static str,
    field: &'static str,
    label: sharex_l10n::Key,
    password: bool,
) -> View {
    let box_el = if password {
        input()
            .value(move || ui.field(page, field))
            .on_change(move |v: &str| ui.set_field(page, field, v.to_owned()))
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
            move || ui.field(page, field),
            move |v| ui.set_field(page, field, v),
        )
        .into_element()
    };
    labeled_row(t, label, box_el)
}

fn setting_password_row(
    t: ShareXTheme,
    ui: DestUi,
    label: sharex_l10n::Key,
    path: &'static [Step],
) -> View {
    labeled_row(
        t,
        label,
        input()
            .value(move || ui.config.with(|cfg| pages::get_text(cfg, path)))
            .on_change(move |v: &str| {
                let val = v.to_owned();
                ui.update_config(move |cfg| {
                    let _ = pages::set(cfg, path, Value::String(val));
                });
            })
            .masked(true)
            .w(px(300.0))
            .h(px(32.0))
            .px_2()
            .rounded(px(4.0))
            .bg(move || t.control_bg())
            .border_1()
            .border_color(move || t.control_border())
            .text_color(move || t.text()),
    )
}

pub(crate) fn begin_code(provider: CodeProvider) -> Result<(Pending, String), String> {
    let client = provider
        .client()
        .ok_or_else(|| tr(s::DestinationSettings_Authorization_failed).to_string())?;
    if provider == CodeProvider::Bitly {
        let url = shorteners::bitly_authorization_url(&client.0);
        return Ok((Pending::Bitly(OAuth2Info::new(client.0, client.1)), url));
    }
    let oauth = instance_oauth::oauth2_client_config_for(provider.uploader())
        .ok_or("no OAuth client configuration")?;
    let pending = instance_oauth::begin_pasted_code(provider.uploader(), client, &oauth)?;
    let url = pending.url.clone();
    Ok((Pending::Code(Box::new(pending)), url))
}

/// Renders the account card for `page_id` if that uploader uses account authentication.
pub(crate) fn account_card(t: ShareXTheme, page: &'static str, ui: DestUi) -> Option<View> {
    Some(match page {
        "imgur" => code_card(t, page, CodeProvider::Imgur, ui),
        "gist" => code_card(t, page, CodeProvider::Gist, ui),
        "dropbox" => code_card(t, page, CodeProvider::Dropbox, ui),
        "onedrive" => code_card(t, page, CodeProvider::OneDrive, ui),
        "box" => code_card(t, page, CodeProvider::Box, ui),
        "bitly" => code_card(t, page, CodeProvider::Bitly, ui),
        "google-drive" => google_card(t, page, GoogleProvider::Drive, ui),
        "youtube" => google_card(t, page, GoogleProvider::YouTube, ui),
        "google-cloud-storage" => google_card(t, page, GoogleProvider::CloudStorage, ui),
        "flickr" => flickr_card(t, page, ui),
        "mega" => mega_card(t, page, ui),
        "imageshack" => imageshack_card(t, page, ui),
        "pastebin" => pastebin_card(t, page, ui),
        "paste-ee" => card(t)
            .child(section_heading(t, tr(s::DestinationSettings_Account)))
            .child(view().flex_row().gap_2().child(action_button(
                t,
                tr(s::DestinationSettings_Get_user_key),
                ActionVariant::Primary,
                move || {
                    let url = format!(
                        "https://paste.ee/account/api/authorize/{}",
                        api_keys::PASTE_EE_KEY
                    );
                    open_browser_url(&url);
                },
            ))),
        "puush" => {
            const PUUSH_KEY: &[Step] = &[Step::Key("PuushAPIKey")];
            key_login_card(t, page, "puush", PUUSH_KEY, ui)
        }
        "lobfile" => {
            const LOBFILE_KEY: &[Step] = &[Step::Key("LithiioSettings"), Step::Key("UserAPIKey")];
            key_login_card(t, page, "LobFile", LOBFILE_KEY, ui)
        }
        "pushbullet" => pushbullet_card(t, page, ui),
        _ => return None,
    })
}

fn code_card(t: ShareXTheme, page: &'static str, provider: CodeProvider, ui: DestUi) -> View {
    card(t)
        .gap_2()
        .child(section_heading(t, tr(s::DestinationSettings_Account)))
        .child(status_row(t, ui, page, move |cfg| {
            let connected = provider
                .account_ref(cfg)
                .is_some_and(OAuth2Info::is_authorized);
            (connected_text(connected).into(), Some(connected))
        }))
        .child(own_input_row(
            t,
            ui,
            page,
            "code",
            s::DestinationSettings_Authorization_code,
            false,
        ))
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .gap_2()
                .child(action_button(
                    t,
                    tr(s::DestinationSettings_Open_authorization_page),
                    ActionVariant::Primary,
                    move || match begin_code(provider) {
                        Ok((pending, url)) => {
                            ui.restart(page);
                            ui.pending.update(|m| {
                                m.insert(page, pending);
                            });
                            open_browser_url(&url);
                            ui.set_status(
                                page,
                                tr(s::DestinationSettings_Authorization_page_opened),
                                None,
                            );
                        }
                        Err(e) => ui.set_status(
                            page,
                            sanitize_status_error(&e, s::DestinationSettings_Authorization_failed),
                            Some(false),
                        ),
                    },
                ))
                .child(action_button(
                    t,
                    tr(s::DestinationSettings_Complete_authorization),
                    ActionVariant::Secondary,
                    move || {
                        let code = ui.field(page, "code").trim().to_owned();
                        let pending = ui.pending.with_untracked(|m| m.get(page).cloned());
                        let Some(pending) = pending.filter(|_| !code.is_empty()) else {
                            ui.set_status(
                                page,
                                tr(s::DestinationSettings_Authorization_failed),
                                Some(false),
                            );
                            return;
                        };
                        run_bg(
                            ui,
                            page,
                            move |job| match pending {
                                Pending::Code(p) => {
                                    instance_oauth::complete_pasted_code(&job, &p, &code)
                                        .map(|signed| signed.into_account())
                                }
                                Pending::Bitly(mut info) => {
                                    let mut errors = Vec::new();
                                    if shorteners::bitly_exchange_code(
                                        &job,
                                        &mut errors,
                                        &mut info,
                                        &code,
                                    ) {
                                        Ok(info)
                                    } else {
                                        Err(failed(
                                            errors,
                                            s::DestinationSettings_Authorization_failed,
                                        )
                                        .0)
                                    }
                                }
                                Pending::OAuth1(_) => {
                                    Err(tr(s::DestinationSettings_Authorization_failed).into())
                                }
                            },
                            move |result| match result {
                                Ok(info) => {
                                    ui.update_config(|cfg| {
                                        *provider.account(cfg) = Some(info);
                                        cfg.legacy_secrets.forget_prefix(provider.oauth_prefix());
                                    });
                                    ui.reset_provider_state(page);
                                    success(true, s::DestinationSettings_Authorization_failed)
                                }
                                Err(e) => (
                                    sanitize_status_error(
                                        &e,
                                        s::DestinationSettings_Authorization_failed,
                                    ),
                                    Some(false),
                                ),
                            },
                        );
                    },
                ))
                .child(action_button(
                    t,
                    tr(s::DestinationSettings_Refresh_token),
                    ActionVariant::Secondary,
                    move || {
                        let account = ui
                            .config
                            .with_untracked(|cfg| provider.account_ref(cfg).cloned());
                        let Some(mut info) = account.filter(|_| {
                            matches!(
                                provider,
                                CodeProvider::Imgur | CodeProvider::OneDrive | CodeProvider::Box
                            )
                        }) else {
                            ui.set_status(
                                page,
                                tr(s::DestinationSettings_Token_refresh_failed),
                                Some(false),
                            );
                            return;
                        };
                        let coordinator = ui
                            .config
                            .with_untracked(|cfg| cfg.refresh_coordinator.clone());
                        run_bg(
                            ui,
                            page,
                            move |job| {
                                let mut errors = Vec::new();
                                let ok = match provider {
                                    CodeProvider::Imgur => {
                                        imgur::refresh_access_token(&job, &mut errors, &mut info)
                                    }
                                    CodeProvider::OneDrive => {
                                        onedrive::refresh_token(&job, &mut errors, &mut info)
                                    }
                                    _ => box_storage::refresh_token_with_coordinator(
                                        &job,
                                        &mut errors,
                                        &mut info,
                                        &coordinator,
                                    ),
                                };
                                if ok {
                                    Ok(info)
                                } else {
                                    Err(failed(errors, s::DestinationSettings_Token_refresh_failed)
                                        .0)
                                }
                            },
                            move |result| match result {
                                Ok(info) => {
                                    ui.update_config(|cfg| {
                                        *provider.account(cfg) = Some(info);
                                        cfg.legacy_secrets.forget_prefix(provider.oauth_prefix());
                                    });
                                    success(true, s::DestinationSettings_Token_refresh_failed)
                                }
                                Err(e) => (
                                    sanitize_status_error(
                                        &e,
                                        s::DestinationSettings_Token_refresh_failed,
                                    ),
                                    Some(false),
                                ),
                            },
                        );
                    },
                ))
                .child(action_button(
                    t,
                    tr(s::DestinationSettings_Disconnect),
                    ActionVariant::Ghost,
                    move || {
                        ui.update_config(|cfg| {
                            *provider.account(cfg) = None;
                            match provider {
                                CodeProvider::Imgur => {
                                    cfg.imgur_selected_album = None;
                                    cfg.imgur_album_list = None;
                                }
                                CodeProvider::OneDrive => {
                                    cfg.onedrive_v2_selected_folder = Default::default()
                                }
                                CodeProvider::Box => cfg.box_selected_folder = Default::default(),
                                CodeProvider::Gist
                                | CodeProvider::Dropbox
                                | CodeProvider::Bitly => {}
                            }
                            cfg.legacy_secrets.forget_prefix(provider.oauth_prefix());
                        });
                        ui.forget(page);
                    },
                )),
        )
}

fn google_card(t: ShareXTheme, page: &'static str, provider: GoogleProvider, ui: DestUi) -> View {
    card(t)
        .gap_2()
        .child(section_heading(t, tr(s::DestinationSettings_Account)))
        .child(status_row(t, ui, page, move |cfg| {
            let (info, user) = provider.account(cfg);
            let connected = info.as_ref().is_some_and(|i| i.is_authorized());
            let name = user
                .map(|u| u.name.trim())
                .filter(|n| connected && !n.is_empty());
            let label = match name {
                Some(n) => tr(s::DestinationSettings_Connected_as).replace("{0}", n),
                None => connected_text(connected).into(),
            };
            (label, Some(connected))
        }))
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .gap_2()
                .child(action_button(
                    t,
                    tr(s::DestinationSettings_Connect_account),
                    ActionVariant::Primary,
                    move || {
                        let (Some(client), Some(oauth)) = (
                            provider.client(),
                            instance_oauth::oauth2_client_config_for(provider.uploader()),
                        ) else {
                            ui.set_status(
                                page,
                                tr(s::DestinationSettings_Authorization_failed),
                                Some(false),
                            );
                            return;
                        };
                        ui.restart(page);
                        let cancel = ui.cancel_flag(page);
                        ui.oauth_listener.begin(cancel, move || ui.forget(page));
                        ui.set_status(
                            page,
                            tr(s::DestinationSettings_Authorization_page_opened),
                            None,
                        );
                        run_bg(
                            ui,
                            page,
                            move |job| {
                                instance_oauth::authorize_instance(
                                    &job,
                                    provider.uploader(),
                                    client,
                                    &oauth,
                                    open_browser_url,
                                    SIGN_IN_TIMEOUT,
                                )
                                .map(|signed| {
                                    let user = OAuthUserInfo {
                                        name: signed.who.clone(),
                                        ..Default::default()
                                    };
                                    (signed.into_account(), user)
                                })
                            },
                            move |result| {
                                ui.oauth_listener.finish();
                                match result {
                                    Ok((info, user)) => {
                                        let name = user.name.clone();
                                        ui.update_config(|cfg| {
                                            provider.set_account(cfg, Some(info), Some(user))
                                        });
                                        let msg = if name.trim().is_empty() {
                                            tr(s::DestinationSettings_Connected).into()
                                        } else {
                                            tr(s::DestinationSettings_Connected_as)
                                                .replace("{0}", &name)
                                        };
                                        (msg, Some(true))
                                    }
                                    Err(e) => (
                                        sanitize_status_error(
                                            &e,
                                            s::DestinationSettings_Authorization_failed,
                                        ),
                                        Some(false),
                                    ),
                                }
                            },
                        );
                    },
                ))
                .child(action_button(
                    t,
                    tr(s::DestinationSettings_Disconnect),
                    ActionVariant::Ghost,
                    move || {
                        ui.update_config(|cfg| provider.set_account(cfg, None, None));
                        ui.oauth_listener.finish();
                        ui.forget(page);
                    },
                )),
        )
}

fn flickr_card(t: ShareXTheme, page: &'static str, ui: DestUi) -> View {
    card(t)
        .gap_2()
        .child(section_heading(t, tr(s::DestinationSettings_Account)))
        .child(status_row(t, ui, page, |cfg| {
            let connected = cfg
                .flickr_oauth_info
                .as_ref()
                .is_some_and(OAuthInfo::is_authorized);
            (connected_text(connected).into(), Some(connected))
        }))
        .child(own_input_row(
            t,
            ui,
            page,
            "code",
            s::DestinationSettings_Verification_code,
            false,
        ))
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .gap_2()
                .child(action_button(
                    t,
                    tr(s::DestinationSettings_Open_authorization_page),
                    ActionVariant::Primary,
                    move || {
                        let Some(mut info) = api_keys::oauth1_info("Flickr") else {
                            ui.set_status(
                                page,
                                tr(s::DestinationSettings_Authorization_failed),
                                Some(false),
                            );
                            return;
                        };
                        run_bg(
                            ui,
                            page,
                            move |job| {
                                let mut errors = Vec::new();
                                image_hosts::flickr_authorization_url(&job, &mut errors, &mut info)
                                    .map(|url| (info, url))
                                    .ok_or(errors)
                            },
                            move |result| match result {
                                Ok((info, url)) => {
                                    ui.pending.update(|m| {
                                        m.insert(page, Pending::OAuth1(info));
                                    });
                                    open_browser_url(&url);
                                    (
                                        tr(s::DestinationSettings_Authorization_page_opened).into(),
                                        None,
                                    )
                                }
                                Err(errors) => {
                                    failed(errors, s::DestinationSettings_Authorization_failed)
                                }
                            },
                        );
                    },
                ))
                .child(action_button(
                    t,
                    tr(s::DestinationSettings_Complete_authorization),
                    ActionVariant::Secondary,
                    move || {
                        let code = ui.field(page, "code").trim().to_owned();
                        let pending = ui.pending.with_untracked(|m| m.get(page).cloned());
                        let Some(Pending::OAuth1(mut info)) = pending.filter(|_| !code.is_empty())
                        else {
                            ui.set_status(
                                page,
                                tr(s::DestinationSettings_Authorization_failed),
                                Some(false),
                            );
                            return;
                        };
                        run_bg(
                            ui,
                            page,
                            move |job| {
                                let mut errors = Vec::new();
                                if image_hosts::flickr_access_token(
                                    &job,
                                    &mut errors,
                                    &mut info,
                                    &code,
                                ) {
                                    Ok(info)
                                } else {
                                    Err(errors)
                                }
                            },
                            move |result| match result {
                                Ok(info) => {
                                    ui.update_config(|cfg| {
                                        cfg.flickr_oauth_info = Some(info);
                                        cfg.legacy_secrets.forget_prefix("/FlickrOAuthInfo/");
                                    });
                                    success(true, s::DestinationSettings_Authorization_failed)
                                }
                                Err(errors) => {
                                    failed(errors, s::DestinationSettings_Authorization_failed)
                                }
                            },
                        );
                    },
                ))
                .child(action_button(
                    t,
                    tr(s::DestinationSettings_Disconnect),
                    ActionVariant::Ghost,
                    move || {
                        ui.update_config(|cfg| {
                            cfg.flickr_oauth_info = None;
                            cfg.legacy_secrets.forget_prefix("/FlickrOAuthInfo/");
                        });
                        ui.forget(page);
                    },
                )),
        )
}

fn disconnect_mega(cfg: &mut UploadersConfig) {
    cfg.mega_session_id.clear();
    cfg.mega_master_key.clear();
    cfg.mega_selected_folder = Default::default();
    cfg.legacy_secrets.forget_prefix("/Mega");
}

fn mega_card(t: ShareXTheme, page: &'static str, ui: DestUi) -> View {
    card(t)
        .gap_2()
        .child(section_heading(t, tr(s::DestinationSettings_Account)))
        .child(labeled_row(
            t,
            s::DestinationSettings_Field_Email,
            text_box(
                t,
                Some(300.0),
                move || ui.config.with(|c| c.mega_email.clone()),
                move |v| {
                    ui.update_config(|cfg| {
                        if cfg.mega_email != v {
                            cfg.mega_email = v;
                            disconnect_mega(cfg);
                        }
                    });
                    ui.forget(page);
                },
            ),
        ))
        .child(labeled_row(
            t,
            s::DestinationSettings_Field_Password,
            input()
                .value(move || ui.config.with(|c| c.mega_password.clone()))
                .on_change(move |v: &str| {
                    let v = v.to_owned();
                    ui.update_config(|cfg| {
                        if cfg.mega_password != v {
                            let prot = legacy::is_protected(&v);
                            if prot && !sharex_uploaders::sys::HAS_DPAPI {
                                return;
                            }
                            cfg.mega_password = v.clone();
                            disconnect_mega(cfg);
                            if prot {
                                cfg.legacy_secrets.mark_entered("/MegaPassword", &v);
                            }
                        }
                    });
                    ui.forget(page);
                })
                .masked(true)
                .w(px(300.0))
                .h(px(32.0))
                .px_2()
                .rounded(px(4.0))
                .bg(move || t.control_bg())
                .border_1()
                .border_color(move || t.control_border())
                .text_color(move || t.text()),
        ))
        .child(own_input_row(
            t,
            ui,
            page,
            "2fa",
            s::DestinationSettings_Enter_current_two_factor_authentication_code,
            false,
        ))
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .gap_2()
                .child(action_button(
                    t,
                    tr(s::DestinationSettings_Log_in),
                    ActionVariant::Primary,
                    move || {
                        let (email, password) = ui
                            .config
                            .with_untracked(|c| (c.mega_email.clone(), c.mega_password.clone()));
                        let code = ui.field(page, "2fa");
                        let code_opt = (!code.trim().is_empty()).then(|| code.trim().to_owned());
                        run_bg(
                            ui,
                            page,
                            move |job| mega::login(&job, &email, &password, code_opt.as_deref()),
                            move |result| match result {
                                Ok(session) => {
                                    ui.update_config(|cfg| {
                                        cfg.mega_password.clear();
                                        disconnect_mega(cfg);
                                        cfg.mega_session_id = session.session_id;
                                        cfg.mega_master_key = session.master_key;
                                        cfg.legacy_secrets.forget_pointer("/MegaPassword");
                                    });
                                    ui.reset_provider_state(page);
                                    success(true, s::DestinationSettings_Login_failed)
                                }
                                Err(e) => (
                                    sanitize_status_error(&e, s::DestinationSettings_Login_failed),
                                    Some(false),
                                ),
                            },
                        );
                    },
                ))
                .child(action_button(
                    t,
                    tr(s::DestinationSettings_Disconnect),
                    ActionVariant::Ghost,
                    move || {
                        ui.update_config(disconnect_mega);
                        ui.forget(page);
                    },
                )),
        )
        .child(status_row(t, ui, page, |cfg| {
            let connected =
                !cfg.mega_session_id.trim().is_empty() && !cfg.mega_master_key.trim().is_empty();
            (connected_text(connected).into(), Some(connected))
        }))
}

fn imageshack_card(t: ShareXTheme, page: &'static str, ui: DestUi) -> View {
    card(t)
        .gap_2()
        .child(section_heading(t, tr(s::DestinationSettings_Account)))
        .child(status_row(t, ui, page, |cfg| {
            let connected = cfg
                .image_shack_settings
                .auth_token
                .as_deref()
                .is_some_and(|tok| !tok.is_empty());
            (connected_text(connected).into(), Some(connected))
        }))
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .gap_2()
                .child(action_button(
                    t,
                    tr(s::DestinationSettings_Log_in),
                    ActionVariant::Primary,
                    move || {
                        let mut options =
                            ui.config.with_untracked(|c| c.image_shack_settings.clone());
                        run_bg(
                            ui,
                            page,
                            move |job| {
                                let mut errors = Vec::new();
                                if image_hosts::imageshack_authenticate(
                                    &job,
                                    &mut errors,
                                    &mut options,
                                ) {
                                    Ok(options.auth_token)
                                } else {
                                    Err(errors)
                                }
                            },
                            move |result| match result {
                                Ok(token) => {
                                    ui.update_config(|cfg| {
                                        cfg.image_shack_settings.auth_token = token
                                    });
                                    success(true, s::DestinationSettings_Login_failed)
                                }
                                Err(errors) => failed(errors, s::DestinationSettings_Login_failed),
                            },
                        );
                    },
                ))
                .child(action_button(
                    t,
                    tr(s::DestinationSettings_Public_profile),
                    ActionVariant::Secondary,
                    move || {
                        if let Some(name) = ui
                            .config
                            .with_untracked(|c| c.image_shack_settings.username.clone())
                            .filter(|n| !n.trim().is_empty())
                        {
                            let url = format!(
                                "https://imageshack.com/user/{}",
                                sharex_uploaders::url::url_encode(name.trim(), false)
                            );
                            open_browser_url(&url);
                        }
                    },
                ))
                .child(action_button(
                    t,
                    tr(s::DestinationSettings_My_images),
                    ActionVariant::Secondary,
                    move || {
                        open_browser_url("https://imageshack.com/my/images");
                    },
                )),
        )
}

fn pastebin_card(t: ShareXTheme, page: &'static str, ui: DestUi) -> View {
    card(t)
        .gap_2()
        .child(section_heading(t, tr(s::DestinationSettings_Account)))
        .child(status_row(t, ui, page, |cfg| {
            let connected = cfg
                .pastebin_settings
                .user_key
                .as_deref()
                .is_some_and(|k| !k.is_empty());
            (connected_text(connected).into(), Some(connected))
        }))
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .gap_2()
                .child(action_button(
                    t,
                    tr(s::DestinationSettings_Log_in),
                    ActionVariant::Primary,
                    move || {
                        let mut settings =
                            ui.config.with_untracked(|c| c.pastebin_settings.clone());
                        run_bg(
                            ui,
                            page,
                            move |job| {
                                let mut errors = Vec::new();
                                if text_hosts::pastebin_login(
                                    &job,
                                    &mut errors,
                                    api_keys::PASTEBIN_KEY,
                                    &mut settings,
                                ) {
                                    Ok(settings.user_key)
                                } else {
                                    Err(errors)
                                }
                            },
                            move |result| match result {
                                Ok(key) => {
                                    ui.update_config(|cfg| {
                                        cfg.pastebin_settings.user_key = key;
                                        cfg.legacy_secrets
                                            .forget_pointer("/PastebinSettings/UserKey");
                                    });
                                    success(true, s::DestinationSettings_Login_failed)
                                }
                                Err(errors) => failed(errors, s::DestinationSettings_Login_failed),
                            },
                        );
                    },
                ))
                .child(action_button(
                    t,
                    tr(s::DestinationSettings_Register),
                    ActionVariant::Secondary,
                    || {
                        open_browser_url("https://pastebin.com/signup");
                    },
                )),
        )
}

fn key_login_card(
    t: ShareXTheme,
    page: &'static str,
    service: &'static str,
    key_path: &'static [Step],
    ui: DestUi,
) -> View {
    card(t)
        .gap_2()
        .child(section_heading(
            t,
            tr(s::DestinationSettings_Service_account).replace("{0}", service),
        ))
        .child(own_input_row(
            t,
            ui,
            page,
            "username",
            s::DestinationSettings_Email_or_username,
            false,
        ))
        .child(own_input_row(
            t,
            ui,
            page,
            "password",
            s::DestinationSettings_Password,
            true,
        ))
        .child(setting_password_row(
            t,
            ui,
            s::DestinationSettings_API_key,
            key_path,
        ))
        .child(view().flex_row().gap_2().child(action_button(
            t,
            tr(s::DestinationSettings_Log_in),
            ActionVariant::Primary,
            move || {
                let username = ui.field(page, "username");
                let password = ui.field(page, "password");
                run_bg(
                    ui,
                    page,
                    move |job| {
                        if service == "puush" {
                            file_hosts::puush_login(&job, &username, &password)
                                .ok_or_else(|| tr(s::DestinationSettings_Login_failed).to_string())
                        } else {
                            file_hosts::lobfile_fetch_api_key_at(
                                &job,
                                &username,
                                &password,
                                file_hosts::LOBFILE_API_URL,
                            )
                        }
                    },
                    move |result| match result {
                        Ok(key) if !key.trim().is_empty() => {
                            let mut saved = Ok(());
                            ui.update_config(|cfg| {
                                saved = pages::set(cfg, key_path, Value::String(key));
                            });
                            match saved {
                                Ok(()) => {
                                    ui.set_field(page, "password", String::new());
                                    (
                                        tr(s::DestinationSettings_API_key_retrieved).into(),
                                        Some(true),
                                    )
                                }
                                Err(e) => (
                                    sanitize_status_error(&e, s::DestinationSettings_Login_failed),
                                    Some(false),
                                ),
                            }
                        }
                        Ok(_) => (tr(s::DestinationSettings_Login_failed).into(), Some(false)),
                        Err(e) => (
                            sanitize_status_error(&e, s::DestinationSettings_Login_failed),
                            Some(false),
                        ),
                    },
                );
            },
        )))
        .child(status_row(t, ui, page, |_| {
            (
                tr(s::DestinationSettings_Enter_credentials_to_retrieve_API_key).into(),
                None,
            )
        }))
}

fn pushbullet_card(t: ShareXTheme, page: &'static str, ui: DestUi) -> View {
    const PB_KEY: &[Step] = &[Step::Key("PushbulletSettings"), Step::Key("UserAPIKey")];
    let devices_chips = each(
        move || {
            ui.config.with(|cfg| {
                cfg.pushbullet_settings
                    .device_list
                    .iter()
                    .enumerate()
                    .map(|(i, d)| {
                        (
                            i,
                            d.name.clone().unwrap_or_else(|| {
                                tr(s::DestinationSettings_Unnamed_device).into()
                            }),
                        )
                    })
                    .collect::<Vec<_>>()
            })
        },
        |(i, name)| format!("{i}:{name}"),
        move |item, _| {
            let (idx, name) = item.get_untracked();
            sharex_nsh_ui::choice_chip(
                t,
                name,
                move || {
                    ui.config
                        .with(|cfg| cfg.pushbullet_settings.selected_device == idx as i32)
                },
                move || {
                    ui.update_config(|cfg| cfg.pushbullet_settings.selected_device = idx as i32)
                },
            )
        },
    );

    card(t)
        .gap_2()
        .child(section_heading(
            t,
            tr(s::DestinationSettings_Account_and_devices),
        ))
        .child(setting_password_row(
            t,
            ui,
            s::DestinationSettings_API_key,
            PB_KEY,
        ))
        .child(labeled_row(
            t,
            s::DestinationSettings_Device,
            view().flex_row().flex_wrap().gap_1().child(devices_chips),
        ))
        .child(view().flex_row().gap_2().child(action_button(
            t,
            tr(s::DestinationSettings_Refresh_devices),
            ActionVariant::Secondary,
            move || {
                let key = ui
                    .config
                    .with_untracked(|cfg| cfg.pushbullet_settings.user_api_key.clone());
                run_bg(
                    ui,
                    page,
                    move |job| file_hosts::pushbullet_get_devices(&job, &key),
                    move |result| match result {
                        Ok(devices) => {
                            let mut count = 0;
                            ui.update_config(|cfg| {
                                let settings = &mut cfg.pushbullet_settings;
                                if usize::try_from(settings.selected_device)
                                    .ok()
                                    .is_none_or(|i| i >= devices.len())
                                {
                                    settings.selected_device =
                                        if devices.is_empty() { -1 } else { 0 };
                                }
                                settings.device_list = devices;
                                count = settings.device_list.len();
                            });
                            let label = match count {
                                0 => tr(s::DestinationSettings_No_devices_loaded).into(),
                                1 => tr(s::DestinationSettings_Device_count_singular)
                                    .replace("{0}", "1"),
                                n => tr(s::DestinationSettings_Device_count_plural)
                                    .replace("{0}", &n.to_string()),
                            };
                            (label, None)
                        }
                        Err(e) => (
                            sanitize_status_error(&e, s::Common_Unknown_error),
                            Some(false),
                        ),
                    },
                );
            },
        )))
        .child(status_row(t, ui, page, |cfg| {
            let count = cfg.pushbullet_settings.device_list.len();
            let text = match count {
                0 => tr(s::DestinationSettings_No_devices_loaded).to_string(),
                1 => tr(s::DestinationSettings_Device_count_singular).replace("{0}", "1"),
                n => tr(s::DestinationSettings_Device_count_plural).replace("{0}", &n.to_string()),
            };
            (text, None)
        }))
        .child(hint_text(t, || String::new()))
}
