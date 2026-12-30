//! Custom uploader settings view (`custom_uploader_settings.rs`) (#2009):
//! ports the GPUI Custom uploader settings window (uploader library with search, New, Import,
//! Duplicate, Export, Remove, Export all, Clear all, Update folder, Default uploaders, Overview,
//! Request with Method/URL/Parameters/Headers + `{}` syntax tokens, Body with Arguments/FileFormName
//! or Request data Beautify/Minify, Response URLs + Test URL syntax dialog, and Test runner).

#[allow(unused_imports)]
use crate::file_dialog_compat::{OpenDialog, SaveDialog, pick_paths, pick_save_path};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use nsh_base::{button, input};
use nsh_core::{file_dialog::FileFilter, geometry::px, prelude::*};
use sharex_icons::app as i;
use sharex_l10n::{main as m, tr, ui as a, uploaders as u};
use sharex_nsh_ui::{
    ActionVariant, Rgba8Ext, ShareXTheme, action_button, card, choice_chip, nav_item,
    section_heading, setting_toggle_row,
};
use sharex_uploaders::{
    CustomUploaderItem, Job, UploadResult,
    config::UploadersConfig,
    custom::{
        CustomUploaderBody, CustomUploaderDestinationType as Dest, HttpMethod, syntax::Parser,
    },
    http::ResponseInfo,
};

use crate::{
    settings_task::{hint_text, text_box},
    store::AppStore,
    store_settings::{LocalSlot, headless, job_proxy, load_app_config},
};

const LOGO_PNG: &[u8] = include_bytes!("../assets/ShareX_Logo.png");

const METHODS: [HttpMethod; 5] = [
    HttpMethod::GET,
    HttpMethod::POST,
    HttpMethod::PUT,
    HttpMethod::PATCH,
    HttpMethod::DELETE,
];

const BODIES: [CustomUploaderBody; 6] = [
    CustomUploaderBody::None,
    CustomUploaderBody::MultipartFormData,
    CustomUploaderBody::FormURLEncoded,
    CustomUploaderBody::JSON,
    CustomUploaderBody::XML,
    CustomUploaderBody::Binary,
];

const KINDS: [Dest; 5] = [
    Dest::ImageUploader,
    Dest::TextUploader,
    Dest::FileUploader,
    Dest::URLShortener,
    Dest::URLSharingService,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SyntaxTokenSet {
    Input,
    Output,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SyntaxToken {
    token: &'static str,
    description: sharex_l10n::Key,
}

const INPUT_TOKENS: &[SyntaxToken] = &[
    SyntaxToken {
        token: "{input}",
        description: m::CustomUploaderSettingsWindow_TextOrURLInput,
    },
    SyntaxToken {
        token: "{filename}",
        description: m::CustomUploaderSettingsWindow_UploadedFileName,
    },
    SyntaxToken {
        token: "{random:input1|input2}",
        description: m::CustomUploaderSettingsWindow_RandomSelection,
    },
    SyntaxToken {
        token: "{select:input1|input2}",
        description: m::CustomUploaderSettingsWindow_UserSelection,
    },
    SyntaxToken {
        token: "{inputbox:title|default_value}",
        description: m::CustomUploaderSettingsWindow_UserTextInput,
    },
    SyntaxToken {
        token: "{base64:input}",
        description: m::CustomUploaderSettingsWindow_Base64Encoding,
    },
];

const OUTPUT_TOKENS: &[SyntaxToken] = &[
    SyntaxToken {
        token: "{response}",
        description: m::CustomUploaderSettingsWindow_ResponseText,
    },
    SyntaxToken {
        token: "{responseurl}",
        description: m::CustomUploaderSettingsWindow_ResponseOrRedirectionURL,
    },
    SyntaxToken {
        token: "{header:header_name}",
        description: m::CustomUploaderSettingsWindow_ResponseHeader,
    },
    SyntaxToken {
        token: "{json:path}",
        description: m::CustomUploaderSettingsWindow_JSONPathResponseValue,
    },
    SyntaxToken {
        token: "{xml:path}",
        description: m::CustomUploaderSettingsWindow_XPathResponseValue,
    },
    SyntaxToken {
        token: "{regex:pattern|group}",
        description: m::CustomUploaderSettingsWindow_RegularExpressionResult,
    },
    SyntaxToken {
        token: "{filename}",
        description: m::CustomUploaderSettingsWindow_UploadedFileName,
    },
    SyntaxToken {
        token: "{random:input1|input2}",
        description: m::CustomUploaderSettingsWindow_RandomSelection,
    },
    SyntaxToken {
        token: "{select:input1|input2}",
        description: m::CustomUploaderSettingsWindow_UserSelection,
    },
    SyntaxToken {
        token: "{inputbox:title|default_value}",
        description: m::CustomUploaderSettingsWindow_UserTextInput,
    },
    SyntaxToken {
        token: "{outputbox:title|text}",
        description: m::CustomUploaderSettingsWindow_DisplayOutputText,
    },
    SyntaxToken {
        token: "{base64:input}",
        description: m::CustomUploaderSettingsWindow_Base64Encoding,
    },
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SyntaxTarget {
    RequestUrl,
    ParameterValue(usize),
    HeaderValue(usize),
    ArgumentValue(usize),
    FileFormName,
    BodyData,
    ResultUrl,
    ThumbnailUrl,
    DeletionUrl,
    ErrorMessage,
    SyntaxTest,
}

impl SyntaxTarget {
    fn token_set(self) -> SyntaxTokenSet {
        match self {
            Self::RequestUrl
            | Self::ParameterValue(_)
            | Self::HeaderValue(_)
            | Self::ArgumentValue(_)
            | Self::FileFormName
            | Self::BodyData => SyntaxTokenSet::Input,
            Self::ResultUrl
            | Self::ThumbnailUrl
            | Self::DeletionUrl
            | Self::ErrorMessage
            | Self::SyntaxTest => SyntaxTokenSet::Output,
        }
    }

    fn tokens(self) -> &'static [SyntaxToken] {
        match self.token_set() {
            SyntaxTokenSet::Input => INPUT_TOKENS,
            SyntaxTokenSet::Output => OUTPUT_TOKENS,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum KvMap {
    Parameters,
    Headers,
    Arguments,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CustomModal {
    ClearConfirm,
    Defaults,
    SyntaxTest,
    TextPrompt,
}

fn section_title(index: usize) -> &'static str {
    match index {
        0 => tr(m::CustomUploaderSettingsWindow_Overview),
        1 => tr(m::CustomUploaderSettingsWindow_Request),
        2 => tr(m::CustomUploaderSettingsWindow_Body),
        3 => tr(m::CustomUploaderSettingsWindow_Response),
        _ => tr(m::CustomUploaderSettingsWindow_Test),
    }
}

fn section_icon(index: usize) -> &'static str {
    match index {
        0 => i::DASHBOARD,
        1 => i::SEND,
        2 => i::BRACES,
        3 => i::REPLY,
        _ => i::FLASK,
    }
}

fn kind_name(kind: Dest) -> &'static str {
    match kind {
        k if k == Dest::ImageUploader => tr(m::CustomUploaderSettingsWindow_ImageUploader),
        k if k == Dest::TextUploader => tr(m::CustomUploaderSettingsWindow_TextUploader),
        k if k == Dest::FileUploader => tr(m::CustomUploaderSettingsWindow_FileUploader),
        k if k == Dest::URLShortener => tr(m::CustomUploaderSettingsWindow_URLShortener),
        _ => tr(m::CustomUploaderSettingsWindow_URLSharingService),
    }
}

fn body_name(b: CustomUploaderBody) -> &'static str {
    let fallback = match b {
        CustomUploaderBody::None => "No body",
        CustomUploaderBody::MultipartFormData => "Form data (multipart/form-data)",
        CustomUploaderBody::FormURLEncoded => {
            "Form URL encoded (application/x-www-form-urlencoded)"
        }
        CustomUploaderBody::JSON => "JSON (application/json)",
        CustomUploaderBody::XML => "XML (application/xml)",
        CustomUploaderBody::Binary => "Binary",
    };
    sharex_l10n::tr_name(u::CATALOG, &format!("CustomUploaderBody_{}", b.name()))
        .unwrap_or(fallback)
}

pub(crate) fn initial_selection(count: usize, image_selected: i32) -> Option<usize> {
    (count > 0).then(|| (image_selected.max(0) as usize).min(count - 1))
}

pub(crate) fn fix_selection(selection: i32, removed: i32, reset: i32) -> i32 {
    if selection == removed {
        reset
    } else if selection > removed {
        selection - 1
    } else {
        selection
    }
}

fn default_index(config: &UploadersConfig, kind: Dest) -> i32 {
    match kind {
        k if k == Dest::ImageUploader => config.custom_image_uploader_selected,
        k if k == Dest::TextUploader => config.custom_text_uploader_selected,
        k if k == Dest::FileUploader => config.custom_file_uploader_selected,
        k if k == Dest::URLShortener => config.custom_url_shortener_selected,
        _ => config.custom_url_sharing_service_selected,
    }
}

fn set_default(config: &mut UploadersConfig, kind: Dest, index: i32) {
    let slot = match kind {
        k if k == Dest::ImageUploader => &mut config.custom_image_uploader_selected,
        k if k == Dest::TextUploader => &mut config.custom_text_uploader_selected,
        k if k == Dest::FileUploader => &mut config.custom_file_uploader_selected,
        k if k == Dest::URLShortener => &mut config.custom_url_shortener_selected,
        _ => &mut config.custom_url_sharing_service_selected,
    };
    *slot = index;
}

fn default_kinds(config: &UploadersConfig, index: usize) -> Vec<Dest> {
    let Some(item) = config.custom_uploaders_list.get(index) else {
        return Vec::new();
    };
    KINDS
        .into_iter()
        .filter(|k| item.destination_type.contains(*k) && default_index(config, *k) == index as i32)
        .collect()
}

fn default_for_text(kinds: &[Dest]) -> Option<String> {
    (!kinds.is_empty()).then(|| {
        let joined = kinds
            .iter()
            .map(|k| kind_name(*k))
            .collect::<Vec<_>>()
            .join(", ");
        tr(m::CustomUploaderSettingsWindow_DefaultFor).replace("{0}", &joined)
    })
}

pub(crate) fn duplicate_keys(keys: &[String]) -> Vec<bool> {
    keys.iter()
        .map(|k| !k.is_empty() && keys.iter().filter(|other| *other == k).count() > 1)
        .collect()
}

fn syntax_test_response(last: Option<&ResponseInfo>) -> ResponseInfo {
    match last {
        Some(last) => ResponseInfo {
            bytes: Vec::new(),
            ..last.clone()
        },
        None => ResponseInfo {
            text: "{\n    \"status\": 200,\n    \"data\": {\n        \"link\": \"https:\\/\\/example.com\\/image.png\"\n    }\n}".into(),
            url: "https://example.com/upload".into(),
            ..Default::default()
        },
    }
}

fn syntax_test_expression(url: &str) -> String {
    if url.is_empty() {
        "{json:data.link}".into()
    } else {
        url.into()
    }
}

pub(crate) fn syntax_test_result(info: &ResponseInfo, expression: &str) -> String {
    if expression.is_empty() {
        return String::new();
    }
    let parser = Parser {
        file_name: "example.png".into(),
        response: Some(info.clone()),
        url_encode: true,
        ..Default::default()
    };
    match parser.parse(expression) {
        Ok(r) => r,
        Err(e) => format!("{}\n{e}", tr(m::CustomUploaderSettingsWindow_Error)),
    }
}

fn export_error(item: &CustomUploaderItem) -> Option<&'static str> {
    if item.request_url.trim().is_empty() {
        Some(tr(m::CustomUploaderSettingsWindow_RequestURLRequired))
    } else if item.destination_type.is_empty() {
        Some(tr(m::CustomUploaderSettingsWindow_DestinationRequired))
    } else {
        None
    }
}

pub(crate) fn update_folder(dir: &Path) -> usize {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && p.extension()
                    .is_some_and(|x| x.eq_ignore_ascii_case("sxcu"))
        })
        .filter(|p| {
            match std::fs::read_to_string(p)
                .map_err(anyhow::Error::from)
                .and_then(|t| CustomUploaderItem::from_json(&t))
            {
                Ok(item) => std::fs::write(p, item.to_json()).is_ok(),
                Err(_) => false,
            }
        })
        .count()
}

type TestSample = (Option<Arc<[u8]>>, &'static str, String);

fn test_sample(kind: Dest, text: Option<String>) -> Option<TestSample> {
    Some(match kind {
        k if k == Dest::TextUploader => {
            let text = text.filter(|t| !t.is_empty())?;
            (Some(Arc::from(text.as_bytes())), "Test.txt", text)
        }
        k if k == Dest::URLShortener || k == Dest::URLSharingService => {
            (None, "", "https://getsharex.com".into())
        }
        _ => (Some(Arc::from(LOGO_PNG)), "Test.png", String::new()),
    })
}

fn write_kv_pairs(item: &mut CustomUploaderItem, map: KvMap, rows: &[(String, String)]) {
    let slot = match map {
        KvMap::Parameters => &mut item.parameters,
        KvMap::Headers => &mut item.headers,
        KvMap::Arguments => &mut item.arguments,
    };
    let mut inner = slot.take().unwrap_or_default();
    inner.clear();
    for (k, v) in rows {
        if !k.trim().is_empty() {
            inner.insert(k.clone(), v.clone());
        }
    }
    *slot = (!inner.is_empty()).then_some(inner);
}

#[derive(Clone, Copy)]
struct CustomUi {
    store: AppStore,
    uploaders: LocalSlot<UploadersConfig>,
    selected: Signal<Option<usize>>,
    section: Signal<usize>,
    search: Signal<String>,
    status: Signal<String>,
    testing: Signal<bool>,
    last_response: LocalSlot<Option<ResponseInfo>>,
    last_result: Signal<Option<(bool, String)>>,
    open_syntax: Signal<Option<SyntaxTarget>>,
    kv_params: LocalSlot<Vec<(String, String)>>,
    kv_headers: LocalSlot<Vec<(String, String)>>,
    kv_args: LocalSlot<Vec<(String, String)>>,
    modal: Signal<Option<CustomModal>>,
    syntax_resp: Signal<String>,
    syntax_expr: Signal<String>,
    syntax_info: LocalSlot<ResponseInfo>,
    text_prompt: Signal<String>,
    method_open: Signal<bool>,
    body_open: Signal<bool>,
    default_open: Signal<Option<usize>>,
}

impl CustomUi {
    fn new(store: AppStore, initial: UploadersConfig) -> Self {
        let sel = initial_selection(
            initial.custom_uploaders_list.len(),
            initial.custom_image_uploader_selected,
        );
        let ui = Self {
            store,
            uploaders: LocalSlot::new(initial),
            selected: signal(sel),
            section: signal(0),
            search: signal(String::new()),
            status: signal(tr(m::CustomUploaderSettingsWindow_ChangesApplied).to_owned()),
            testing: signal(false),
            last_response: LocalSlot::new(None),
            last_result: signal(None),
            open_syntax: signal(None),
            kv_params: LocalSlot::new(Vec::new()),
            kv_headers: LocalSlot::new(Vec::new()),
            kv_args: LocalSlot::new(Vec::new()),
            modal: signal(None),
            syntax_resp: signal(String::new()),
            syntax_expr: signal(String::new()),
            syntax_info: LocalSlot::new(ResponseInfo::default()),
            text_prompt: signal(String::new()),
            method_open: signal(false),
            body_open: signal(false),
            default_open: signal(None),
        };
        ui.sync_kv_from_selected();
        ui
    }

    fn sync_kv_from_selected(&self) {
        let Some(item) = self.current_item_untracked() else {
            self.kv_params.set(Vec::new());
            self.kv_headers.set(Vec::new());
            self.kv_args.set(Vec::new());
            return;
        };
        self.kv_params.set(
            item.parameters
                .iter()
                .flatten()
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
        );
        self.kv_headers.set(
            item.headers
                .iter()
                .flatten()
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
        );
        self.kv_args.set(
            item.arguments
                .iter()
                .flatten()
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
        );
    }

    fn select(&self, idx: Option<usize>) {
        let len = self
            .uploaders
            .with_untracked(|c| c.custom_uploaders_list.len());
        self.selected.set(idx.filter(|i| *i < len));
        self.open_syntax.set(None);
        self.method_open.set(false);
        self.body_open.set(false);
        self.default_open.set(None);
        self.sync_kv_from_selected();
    }

    fn current_item_untracked(&self) -> Option<CustomUploaderItem> {
        let idx = self.selected.get_untracked()?;
        self.uploaders
            .with_untracked(|c| c.custom_uploaders_list.get(idx).cloned())
    }

    fn current_item(&self) -> Option<CustomUploaderItem> {
        let idx = self.selected.get()?;
        self.uploaders
            .with(|c| c.custom_uploaders_list.get(idx).cloned())
    }

    fn update_config(&self, edit: impl FnOnce(&mut UploadersConfig)) {
        let mut snap = None;
        self.uploaders.update(|cfg| {
            edit(cfg);
            snap = Some(cfg.clone());
        });
        if let Some(cfg) = snap {
            self.store.save_destination_uploaders(cfg);
        }
    }

    fn edit_selected(&self, edit: impl FnOnce(&mut CustomUploaderItem)) {
        let Some(idx) = self.selected.get_untracked() else {
            return;
        };
        self.update_config(|cfg| {
            if let Some(item) = cfg.custom_uploaders_list.get_mut(idx) {
                edit(item);
            }
        });
    }

    fn kv_slot(&self, map: KvMap) -> LocalSlot<Vec<(String, String)>> {
        match map {
            KvMap::Parameters => self.kv_params,
            KvMap::Headers => self.kv_headers,
            KvMap::Arguments => self.kv_args,
        }
    }

    fn sync_kv_to_item(&self, map: KvMap) {
        let rows = self.kv_slot(map).with_untracked(Clone::clone);
        self.edit_selected(|item| write_kv_pairs(item, map, &rows));
    }

    fn filtered(&self) -> Vec<(usize, String, String)> {
        let q = self.search.get().trim().to_lowercase();
        self.uploaders.with(|cfg| {
            cfg.custom_uploaders_list
                .iter()
                .enumerate()
                .map(|(i, u)| {
                    (
                        i,
                        u.display_name(),
                        sharex_uploaders::url::host_name(&u.request_url),
                    )
                })
                .filter(|(_, title, host)| {
                    q.is_empty()
                        || title.to_lowercase().contains(&q)
                        || host.to_lowercase().contains(&q)
                })
                .collect()
        })
    }

    fn add_uploader(&self, item: CustomUploaderItem) {
        let mut idx = 0;
        self.update_config(|cfg| {
            cfg.custom_uploaders_list.push(item);
            idx = cfg.custom_uploaders_list.len() - 1;
        });
        self.select(Some(idx));
    }

    fn make_default(&self, kind: Dest, index: usize) {
        let Some(name) = self.uploaders.with_untracked(|cfg| {
            cfg.custom_uploaders_list
                .get(index)
                .map(|u| u.display_name())
        }) else {
            return;
        };
        self.update_config(|cfg| set_default(cfg, kind, index as i32));
        self.status.set(
            tr(m::CustomUploaderSettingsWindow_DefaultChanged)
                .replace("{0}", kind_name(kind))
                .replace("{1}", &name),
        );
    }

    fn remove_selected(&self) {
        let Some(index) = self.selected.get_untracked() else {
            return;
        };
        let mut new_len = 0usize;
        self.update_config(|cfg| {
            if index >= cfg.custom_uploaders_list.len() {
                new_len = cfg.custom_uploaders_list.len();
                return;
            }
            cfg.custom_uploaders_list.remove(index);
            let len = cfg.custom_uploaders_list.len() as i32;
            for s in [
                &mut cfg.custom_image_uploader_selected,
                &mut cfg.custom_text_uploader_selected,
                &mut cfg.custom_file_uploader_selected,
                &mut cfg.custom_url_shortener_selected,
                &mut cfg.custom_url_sharing_service_selected,
            ] {
                *s = fix_selection(*s, index as i32, (len - 1).max(0));
            }
            new_len = cfg.custom_uploaders_list.len();
        });
        let next = if new_len == 0 {
            None
        } else {
            Some(index.min(new_len - 1))
        };
        let filtered = self.filtered();
        let resolved = next
            .filter(|n| filtered.iter().any(|(i, _, _)| i == n))
            .or_else(|| filtered.first().map(|(i, _, _)| *i));
        self.select(resolved);
        self.status
            .set(tr(m::CustomUploaderSettingsWindow_Removed).to_owned());
    }

    fn clear_all_confirmed(&self) {
        self.update_config(|cfg| {
            cfg.custom_uploaders_list.clear();
            cfg.custom_image_uploader_selected = 0;
            cfg.custom_text_uploader_selected = 0;
            cfg.custom_file_uploader_selected = 0;
            cfg.custom_url_shortener_selected = 0;
            cfg.custom_url_sharing_service_selected = 0;
        });
        self.select(None);
        self.modal.set(None);
        self.status
            .set(tr(m::CustomUploaderSettingsWindow_AllRemoved).to_owned());
    }

    fn import_paths(&self, paths: Vec<PathBuf>) {
        let mut imported = 0usize;
        for path in paths {
            match std::fs::read_to_string(&path)
                .map_err(anyhow::Error::from)
                .and_then(|t| CustomUploaderItem::from_json(&t))
            {
                Ok(item) => {
                    self.add_uploader(item);
                    imported += 1;
                }
                Err(e) => self.status.set(format!("{}: {e}", path.display())),
            }
        }
        if imported > 0 {
            self.status.set(
                tr(m::CustomUploaderSettingsWindow_ImportedCount)
                    .replace("{0}", &imported.to_string()),
            );
        }
    }

    fn insert_syntax_token(&self, target: SyntaxTarget, token: &str) {
        match target {
            SyntaxTarget::RequestUrl => self.edit_selected(|item| item.request_url.push_str(token)),
            SyntaxTarget::FileFormName => {
                self.edit_selected(|item| item.file_form_name.push_str(token))
            }
            SyntaxTarget::BodyData => self.edit_selected(|item| item.data.push_str(token)),
            SyntaxTarget::ResultUrl => self.edit_selected(|item| item.url.push_str(token)),
            SyntaxTarget::ThumbnailUrl => {
                self.edit_selected(|item| item.thumbnail_url.push_str(token))
            }
            SyntaxTarget::DeletionUrl => {
                self.edit_selected(|item| item.deletion_url.push_str(token))
            }
            SyntaxTarget::ErrorMessage => {
                self.edit_selected(|item| item.error_message.push_str(token))
            }
            SyntaxTarget::SyntaxTest => self.syntax_expr.update(|s| s.push_str(token)),
            SyntaxTarget::ParameterValue(n) => {
                self.kv_params.update(|rows| {
                    if let Some((_, v)) = rows.get_mut(n) {
                        v.push_str(token);
                    }
                });
                self.sync_kv_to_item(KvMap::Parameters);
            }
            SyntaxTarget::HeaderValue(n) => {
                self.kv_headers.update(|rows| {
                    if let Some((_, v)) = rows.get_mut(n) {
                        v.push_str(token);
                    }
                });
                self.sync_kv_to_item(KvMap::Headers);
            }
            SyntaxTarget::ArgumentValue(n) => {
                self.kv_args.update(|rows| {
                    if let Some((_, v)) = rows.get_mut(n) {
                        v.push_str(token);
                    }
                });
                self.sync_kv_to_item(KvMap::Arguments);
            }
        }
        self.open_syntax.set(None);
    }

    fn open_syntax_test(&self) {
        self.open_syntax.set(None);
        let url_expr = self
            .current_item_untracked()
            .map(|i| i.url)
            .unwrap_or_default();
        let info = self
            .last_response
            .with_untracked(|r| syntax_test_response(r.as_ref()));
        self.syntax_resp.set(info.text.clone());
        self.syntax_info.set(info);
        self.syntax_expr.set(syntax_test_expression(&url_expr));
        self.modal.set(Some(CustomModal::SyntaxTest));
    }

    fn run_test(&self, kind: Dest, text: Option<String>) {
        if self.testing.get_untracked() {
            return;
        }
        let app_cfg = load_app_config();
        if app_cfg.disable_upload {
            self.status
                .set(tr(m::CustomUploaderSettingsWindow_TestFailed).to_owned());
            return;
        }
        let Some(item) = self.current_item_untracked() else {
            return;
        };
        let Some((data, file_name, input_text)) = test_sample(kind, text) else {
            self.status
                .set(tr(m::CustomUploaderSettingsWindow_TestCancelled).to_owned());
            return;
        };
        if headless() {
            self.status.set(
                tr(m::CustomUploaderSettingsWindow_Testing).replace("{0}", &item.display_name()),
            );
            self.last_result.set(Some((
                true,
                format!("{} -> {}", kind_name(kind), item.request_url),
            )));
            return;
        }
        self.testing.set(true);
        self.status
            .set(tr(m::CustomUploaderSettingsWindow_Testing).replace("{0}", &item.display_name()));
        let proxy = job_proxy();
        let interaction = self.store.uploader_interaction();
        let ui = *self;
        spawn(async move {
            let (tx, rx) = std::sync::mpsc::channel::<UploadResult>();
            std::thread::spawn(move || {
                let job = Job {
                    proxy,
                    ..Default::default()
                };
                let mut temp = UploadersConfig::default();
                temp.custom_uploaders_list.push(item);
                let res = sharex_uploaders::services::custom(
                    &job,
                    &temp,
                    kind,
                    0,
                    data,
                    file_name,
                    &input_text,
                    &interaction,
                );
                let _ = tx.send(res);
            });
            loop {
                if let Ok(res) = rx.try_recv() {
                    ui.testing.set(false);
                    ui.last_response.set(res.response_info.clone());
                    let failed = res.is_error();
                    ui.status.set(
                        tr(if failed {
                            m::CustomUploaderSettingsWindow_TestFailed
                        } else {
                            m::CustomUploaderSettingsWindow_TestCompleted
                        })
                        .to_owned(),
                    );
                    let detail = if !res.errors.is_empty() {
                        res.errors.join("; ")
                    } else if !res.url.is_empty() {
                        res.url.clone()
                    } else if !res.shortened_url.is_empty() {
                        res.shortened_url.clone()
                    } else {
                        res.response.clone()
                    };
                    ui.last_result.set(Some((!failed, detail)));
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
        });
    }
}

fn syntax_row(
    t: ShareXTheme,
    ui: CustomUi,
    label: &'static str,
    target: SyntaxTarget,
    read: impl Fn() -> String + Copy + 'static,
    write: impl Fn(String) + Copy + 'static,
) -> View {
    let menu_open = move || ui.open_syntax.get() == Some(target);
    let field_row = view()
        .flex_row()
        .items_center()
        .gap_2()
        .child(view().flex_1().child(text_box(t, None, read, write)))
        .child(action_button(
            t,
            tr(m::CustomUploaderSettingsWindow_InsertSyntaxToken),
            ActionVariant::Secondary,
            move || {
                ui.open_syntax
                    .set(if ui.open_syntax.get_untracked() == Some(target) {
                        None
                    } else {
                        Some(target)
                    });
            },
        ));

    view()
        .gap_1()
        .child(
            text(label)
                .text_size(px(12.0))
                .text_color(move || t.text_secondary()),
        )
        .child(field_row)
        .child(when(menu_open, move || {
            let mut list = view()
                .gap_1()
                .p_2()
                .rounded(px(4.0))
                .bg(move || t.bg_main())
                .border_1()
                .border_color(move || t.control_border());
            for entry in target.tokens() {
                let tok = entry.token;
                let desc = tr(entry.description);
                list = list.child(
                    button()
                        .on_press(move || ui.insert_syntax_token(target, tok))
                        .px_2()
                        .py_1()
                        .rounded(px(4.0))
                        .bg(move || t.control_bg())
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .gap_3()
                                .child(text(tok).text_size(px(12.0)).text_color(move || t.text()))
                                .child(
                                    text(desc)
                                        .text_size(px(11.0))
                                        .text_color(move || t.text_secondary()),
                                ),
                        ),
                );
            }
            list
        }))
}

fn kv_editor_card(t: ShareXTheme, ui: CustomUi, map: KvMap, title: &'static str) -> View {
    let slot = ui.kv_slot(map);
    card(t)
        .gap_2()
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .child(section_heading(t, title))
                .child(action_button(
                    t,
                    format!("{title}: {}", tr(m::CustomUploaderKeyValueEditor_Add)),
                    ActionVariant::Secondary,
                    move || {
                        slot.update(|rows| rows.push((String::new(), String::new())));
                    },
                )),
        )
        .child(each(
            move || slot.with(|rows| (0..rows.len()).collect::<Vec<_>>()),
            |idx| *idx,
            move |idx_sig, _| {
                let idx = idx_sig.get_untracked();
                let val_target = match map {
                    KvMap::Parameters => SyntaxTarget::ParameterValue(idx),
                    KvMap::Headers => SyntaxTarget::HeaderValue(idx),
                    KvMap::Arguments => SyntaxTarget::ArgumentValue(idx),
                };
                let is_dup = move || {
                    slot.with(|rows| {
                        let keys: Vec<String> = rows.iter().map(|(k, _)| k.clone()).collect();
                        duplicate_keys(&keys).get(idx).copied().unwrap_or(false)
                    })
                };
                view()
                    .gap_1()
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(
                                input()
                                    .placeholder(tr(m::CustomUploaderKeyValueEditor_Name))
                                    .value(move || {
                                        slot.with(|rows| {
                                            rows.get(idx)
                                                .map(|(k, _)| k.clone())
                                                .unwrap_or_default()
                                        })
                                    })
                                    .on_change(move |v: &str| {
                                        let next = v.to_owned();
                                        slot.update(|rows| {
                                            if let Some((k, _)) = rows.get_mut(idx) {
                                                *k = next;
                                            }
                                        });
                                        ui.sync_kv_to_item(map);
                                    })
                                    .w(px(170.0))
                                    .h(px(32.0))
                                    .px_2()
                                    .rounded(px(4.0))
                                    .bg(move || t.control_bg())
                                    .border_1()
                                    .border_color(move || t.control_border())
                                    .text_color(move || t.text()),
                            )
                            .child(
                                input()
                                    .placeholder(tr(m::CustomUploaderKeyValueEditor_Value))
                                    .value(move || {
                                        slot.with(|rows| {
                                            rows.get(idx)
                                                .map(|(_, v)| v.clone())
                                                .unwrap_or_default()
                                        })
                                    })
                                    .on_change(move |v: &str| {
                                        let next = v.to_owned();
                                        slot.update(|rows| {
                                            if let Some((_, val)) = rows.get_mut(idx) {
                                                *val = next;
                                            }
                                        });
                                        ui.sync_kv_to_item(map);
                                    })
                                    .flex_1()
                                    .h(px(32.0))
                                    .px_2()
                                    .rounded(px(4.0))
                                    .bg(move || t.control_bg())
                                    .border_1()
                                    .border_color(move || t.control_border())
                                    .text_color(move || t.text()),
                            )
                            .child(action_button(
                                t,
                                "{ }",
                                ActionVariant::Secondary,
                                move || {
                                    ui.open_syntax.set(
                                        if ui.open_syntax.get_untracked() == Some(val_target) {
                                            None
                                        } else {
                                            Some(val_target)
                                        },
                                    );
                                },
                            ))
                            .child(action_button(
                                t,
                                tr(m::CustomUploaderKeyValueEditor_Remove),
                                ActionVariant::Ghost,
                                move || {
                                    slot.update(|rows| {
                                        if idx < rows.len() {
                                            rows.remove(idx);
                                        }
                                    });
                                    ui.open_syntax.set(None);
                                    ui.sync_kv_to_item(map);
                                },
                            )),
                    )
                    .child(when(is_dup, move || {
                        hint_text(t, || {
                            tr(m::CustomUploaderSettingsWindow_DuplicateNamesNotAllowed).to_owned()
                        })
                    }))
                    .child(when(
                        move || ui.open_syntax.get() == Some(val_target),
                        move || {
                            let mut list = view()
                                .flex_row()
                                .flex_wrap()
                                .gap_1()
                                .p_2()
                                .rounded(px(4.0))
                                .bg(move || t.bg_main());
                            for entry in val_target.tokens() {
                                let tok = entry.token;
                                list = list.child(
                                    button()
                                        .on_press(move || ui.insert_syntax_token(val_target, tok))
                                        .px_2()
                                        .py_1()
                                        .rounded(px(4.0))
                                        .bg(move || t.control_bg())
                                        .child(
                                            text(tok)
                                                .text_size(px(11.0))
                                                .text_color(move || t.text()),
                                        ),
                                );
                            }
                            list
                        },
                    ))
            },
        ))
}

fn render_library_sidebar(t: ShareXTheme, ui: CustomUi) -> View {
    let count_text = move || {
        let filtered_len = ui.filtered().len();
        let total = ui.uploaders.with(|c| c.custom_uploaders_list.len());
        if filtered_len == total {
            tr(if total == 1 {
                m::CustomUploaderSettingsWindow_UploaderCount
            } else {
                m::CustomUploaderSettingsWindow_UploaderCountPlural
            })
            .replace("{0}", &total.to_string())
        } else {
            tr(m::CustomUploaderSettingsWindow_FilteredUploaderCount)
                .replace("{0}", &filtered_len.to_string())
                .replace("{1}", &total.to_string())
        }
    };
    let dev_mode = load_app_config().dev_mode;

    view()
        .w(px(270.0))
        .flex_shrink_0()
        .gap_2()
        .child(
            view()
                .gap_1()
                .child(section_heading(
                    t,
                    tr(m::CustomUploaderSettingsWindow_UploaderLibrary),
                ))
                .child(hint_text(t, count_text))
                .child(
                    view()
                        .flex_row()
                        .flex_wrap()
                        .gap_1()
                        .child(action_button(
                            t,
                            tr(m::CustomUploaderSettingsWindow_DefaultUploaders),
                            ActionVariant::Secondary,
                            move || {
                                if ui
                                    .uploaders
                                    .with_untracked(|c| !c.custom_uploaders_list.is_empty())
                                {
                                    ui.modal.set(Some(CustomModal::Defaults));
                                }
                            },
                        ))
                        .child(action_button(
                            t,
                            tr(m::CustomUploaderSettingsWindow_Guide),
                            ActionVariant::Ghost,
                            || {
                                crate::destination_accounts::open_browser_url(
                                    "https://getsharex.com/docs/custom-uploader",
                                );
                            },
                        )),
                ),
        )
        .child(
            input()
                .placeholder(tr(m::CustomUploaderSettingsWindow_SearchUploaders))
                .value(move || ui.search.get())
                .on_change(move |v: &str| ui.search.set(v.to_owned()))
                .w_full()
                .h(px(32.0))
                .px_2()
                .rounded(px(4.0))
                .bg(move || t.control_bg())
                .border_1()
                .border_color(move || t.control_border())
                .text_color(move || t.text()),
        )
        .child(
            view()
                .flex_row()
                .gap_2()
                .child(view().flex_1().child(action_button(
                    t,
                    tr(m::CustomUploaderSettingsWindow_New),
                    ActionVariant::Primary,
                    move || {
                        ui.add_uploader(CustomUploaderItem::new());
                        ui.section.set(0);
                        ui.status
                            .set(tr(m::CustomUploaderSettingsWindow_NewCreated).to_owned());
                    },
                )))
                .child(view().flex_1().child(action_button(
                    t,
                    tr(m::CustomUploaderSettingsWindow_Import),
                    ActionVariant::Secondary,
                    move || {
                        if headless() {
                            return;
                        }
                        spawn(async move {
                            let filter = FileFilter::new(
                                tr(m::CustomUploaderSettingsWindow_CustomUploaderFileType),
                                ["sxcu"],
                            );
                            let dialog = OpenDialog::files()
                                .multiple(true)
                                .title(tr(m::CustomUploaderSettingsWindow_ImportDialogTitle))
                                .filter(filter);
                            if let Ok(Some(paths)) = pick_paths(dialog).await {
                                ui.import_paths(paths);
                            }
                        });
                    },
                ))),
        )
        .child(
            card(t)
                .gap_1()
                .child(each(
                    move || ui.filtered(),
                    |(i, name, host)| format!("{i}:{name}:{host}"),
                    move |entry, _| {
                        let (idx, title, host) = entry.get_untracked();
                        let def_note =
                            default_for_text(&ui.uploaders.with(|c| default_kinds(c, idx)));
                        let is_selected = move || ui.selected.get() == Some(idx);
                        button()
                            .on_press(move || ui.select(Some(idx)))
                            .w_full()
                            .px_3()
                            .py_2()
                            .rounded(px(4.0))
                            .bg(move || {
                                if is_selected() {
                                    t.control_bg_hover()
                                } else {
                                    Hsla::transparent_black()
                                }
                            })
                            .child(
                                view()
                                    .gap_1()
                                    .child(
                                        text(title)
                                            .text_size(px(13.0))
                                            .text_color(move || t.text()),
                                    )
                                    .child(
                                        text(host)
                                            .text_size(px(11.0))
                                            .text_color(move || t.text_secondary()),
                                    )
                                    .when_some(def_note, |d, note| {
                                        d.child(
                                            text(note)
                                                .text_size(px(11.0))
                                                .text_color(move || t.accent()),
                                        )
                                    }),
                            )
                    },
                ))
                .child(when(
                    move || ui.filtered().is_empty(),
                    move || {
                        hint_text(t, move || {
                            let total = ui.uploaders.with(|c| c.custom_uploaders_list.len());
                            if total == 0 {
                                tr(m::CustomUploaderSettingsWindow_CreateOrImport).to_owned()
                            } else {
                                tr(m::CustomUploaderSettingsWindow_NoSearchMatches).to_owned()
                            }
                        })
                    },
                )),
        )
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .gap_1()
                .child(action_button(
                    t,
                    tr(m::CustomUploaderSettingsWindow_Duplicate),
                    ActionVariant::Secondary,
                    move || {
                        if let Some(item) = ui.current_item_untracked() {
                            ui.add_uploader(item);
                            ui.status
                                .set(tr(m::CustomUploaderSettingsWindow_Duplicated).to_owned());
                        }
                    },
                ))
                .child(action_button(
                    t,
                    tr(m::CustomUploaderSettingsWindow_Export),
                    ActionVariant::Secondary,
                    move || {
                        let Some(item) = ui.current_item_untracked() else {
                            ui.status
                                .set(tr(m::CustomUploaderSettingsWindow_SelectToExport).to_owned());
                            return;
                        };
                        if let Some(err) = export_error(&item) {
                            ui.status.set(err.to_owned());
                            return;
                        }
                        if headless() {
                            ui.status.set(
                                tr(m::CustomUploaderSettingsWindow_ExportedOne)
                                    .replace("{0}", &item.display_name()),
                            );
                            return;
                        }
                        spawn(async move {
                            let filter = FileFilter::new(
                                tr(m::CustomUploaderSettingsWindow_CustomUploaderFileType),
                                ["sxcu"],
                            );
                            let mut dlg =
                                SaveDialog::new().file_name(item.file_name()).filter(filter);
                            if let Some(dir) = dirs::desktop_dir() {
                                dlg = dlg.directory(dir);
                            }
                            if let Ok(Some(path)) = pick_save_path(dlg).await {
                                match std::fs::write(&path, item.to_json()) {
                                    Ok(()) => ui.status.set(
                                        tr(m::CustomUploaderSettingsWindow_ExportedOne)
                                            .replace("{0}", &item.display_name()),
                                    ),
                                    Err(e) => ui.status.set(e.to_string()),
                                }
                            }
                        });
                    },
                ))
                .child(action_button(
                    t,
                    tr(m::CustomUploaderSettingsWindow_Remove),
                    ActionVariant::Ghost,
                    move || ui.remove_selected(),
                )),
        )
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .gap_1()
                .child(action_button(
                    t,
                    tr(m::CustomUploaderSettingsWindow_ExportAll),
                    ActionVariant::Secondary,
                    move || {
                        let items = ui
                            .uploaders
                            .with_untracked(|c| c.custom_uploaders_list.clone());
                        if items.is_empty() || headless() {
                            return;
                        }
                        spawn(async move {
                            let dlg = OpenDialog::folders()
                                .title(tr(m::CustomUploaderSettingsWindow_ExportAllDialogTitle));
                            if let Ok(Some(paths)) = pick_paths(dlg).await
                                && let Some(dir) = paths.into_iter().next()
                            {
                                let count = items
                                    .iter()
                                    .filter(|i| export_error(i).is_none())
                                    .filter(|i| {
                                        std::fs::write(dir.join(i.file_name()), i.to_json()).is_ok()
                                    })
                                    .count();
                                ui.status.set(
                                    tr(m::CustomUploaderSettingsWindow_ExportedCount)
                                        .replace("{0}", &count.to_string()),
                                );
                            }
                        });
                    },
                ))
                .child(action_button(
                    t,
                    tr(m::CustomUploaderSettingsWindow_ClearAll),
                    ActionVariant::Ghost,
                    move || {
                        if ui
                            .uploaders
                            .with_untracked(|c| !c.custom_uploaders_list.is_empty())
                        {
                            ui.modal.set(Some(CustomModal::ClearConfirm));
                        }
                    },
                )),
        )
        .child(when(
            move || dev_mode,
            move || {
                action_button(
                    t,
                    tr(m::CustomUploaderSettingsWindow_UpdateFolder),
                    ActionVariant::Secondary,
                    move || {
                        if headless() {
                            return;
                        }
                        spawn(async move {
                            let dlg = OpenDialog::folders()
                                .title(tr(m::CustomUploaderSettingsWindow_UpdateFolderDialogTitle));
                            if let Ok(Some(paths)) = pick_paths(dlg).await
                                && let Some(dir) = paths.into_iter().next()
                            {
                                let updated = update_folder(&dir);
                                ui.status.set(
                                    tr(m::CustomUploaderSettingsWindow_UpdatedCount)
                                        .replace("{0}", &updated.to_string()),
                                );
                            }
                        });
                    },
                )
            },
        ))
}

fn render_overview_section(t: ShareXTheme, ui: CustomUi) -> View {
    let idx_now = move || ui.selected.get();
    let cap_cards = {
        let mut grid = view().gap_2();
        for pair in KINDS.chunks(2) {
            let mut row = view().flex_row().flex_wrap().gap_2();
            for &kind in pair {
                let checked = move || {
                    ui.current_item()
                        .is_some_and(|i| i.destination_type.contains(kind))
                };
                let is_default = move || {
                    let Some(idx) = idx_now() else { return false };
                    checked() && ui.uploaders.with(|c| default_index(c, kind) == idx as i32)
                };
                row = row.child(
                    card(t)
                        .flex_1()
                        .gap_1()
                        .child(setting_toggle_row(t, kind_name(kind), checked, move |v| {
                            ui.edit_selected(|item| item.destination_type.set(kind, v));
                        }))
                        .child(when(
                            move || is_default(),
                            move || {
                                text(tr(m::CustomUploaderSettingsWindow_Default))
                                    .text_size(px(12.0))
                                    .text_color(move || t.accent())
                            },
                        ))
                        .child(when(
                            move || checked() && !is_default(),
                            move || {
                                action_button(
                                    t,
                                    format!(
                                        "{}: {}",
                                        kind_name(kind),
                                        tr(m::CustomUploaderSettingsWindow_SetAsDefault)
                                    ),
                                    ActionVariant::Secondary,
                                    move || {
                                        if let Some(idx) = ui.selected.get_untracked() {
                                            ui.make_default(kind, idx);
                                        }
                                    },
                                )
                            },
                        )),
                );
            }
            grid = grid.child(row);
        }
        grid
    };

    view()
        .gap_3()
        .child(
            card(t)
                .gap_2()
                .child(section_heading(
                    t,
                    tr(m::CustomUploaderSettingsWindow_Identity),
                ))
                .child(
                    text(tr(m::CustomUploaderSettingsWindow_Name))
                        .text_size(px(12.0))
                        .text_color(move || t.text_secondary()),
                )
                .child(
                    input()
                        .placeholder(tr(m::CustomUploaderSettingsWindow_NamePlaceholder))
                        .value(move || ui.current_item().map(|i| i.name).unwrap_or_default())
                        .on_change(move |v: &str| ui.edit_selected(|i| i.name = v.to_owned()))
                        .w_full()
                        .h(px(32.0))
                        .px_2()
                        .rounded(px(4.0))
                        .bg(move || t.control_bg())
                        .border_1()
                        .border_color(move || t.control_border())
                        .text_color(move || t.text()),
                ),
        )
        .child(
            card(t)
                .gap_2()
                .child(section_heading(
                    t,
                    tr(m::CustomUploaderSettingsWindow_Capabilities),
                ))
                .child(cap_cards),
        )
        .child(
            card(t)
                .gap_1()
                .child(section_heading(
                    t,
                    tr(m::CustomUploaderSettingsWindow_Endpoint),
                ))
                .child(hint_text(t, move || {
                    ui.current_item().map(|i| i.request_url).unwrap_or_default()
                })),
        )
}

fn render_request_section(t: ShareXTheme, ui: CustomUi) -> View {
    let method_selector = view()
        .gap_1()
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    text(tr(m::CustomUploaderSettingsWindow_Method))
                        .text_size(px(12.0))
                        .text_color(move || t.text_secondary()),
                )
                .child(action_button(
                    t,
                    move || {
                        ui.current_item()
                            .map(|i| i.request_method.name().to_owned())
                            .unwrap_or_else(|| "POST".into())
                    },
                    ActionVariant::Secondary,
                    move || ui.method_open.set(!ui.method_open.get_untracked()),
                )),
        )
        .child(when(
            move || ui.method_open.get(),
            move || {
                let mut chips = view().flex_row().flex_wrap().gap_1();
                for m_val in METHODS {
                    chips = chips.child(choice_chip(
                        t,
                        m_val.name(),
                        move || ui.current_item().is_some_and(|i| i.request_method == m_val),
                        move || {
                            ui.edit_selected(|i| i.request_method = m_val);
                            ui.method_open.set(false);
                        },
                    ));
                }
                chips
            },
        ));

    view()
        .gap_3()
        .child(
            card(t)
                .gap_2()
                .child(section_heading(
                    t,
                    tr(m::CustomUploaderSettingsWindow_Endpoint),
                ))
                .child(method_selector)
                .child(syntax_row(
                    t,
                    ui,
                    tr(m::CustomUploaderSettingsWindow_RequestURL),
                    SyntaxTarget::RequestUrl,
                    move || ui.current_item().map(|i| i.request_url).unwrap_or_default(),
                    move |v| ui.edit_selected(|i| i.request_url = v),
                )),
        )
        .child(kv_editor_card(
            t,
            ui,
            KvMap::Parameters,
            tr(m::CustomUploaderSettingsWindow_Parameters),
        ))
        .child(kv_editor_card(
            t,
            ui,
            KvMap::Headers,
            tr(m::CustomUploaderSettingsWindow_Headers),
        ))
}

fn render_body_section(t: ShareXTheme, ui: CustomUi) -> View {
    let body_kind = move || {
        ui.current_item()
            .map(|i| i.body)
            .unwrap_or(CustomUploaderBody::None)
    };

    let body_card = card(t)
        .gap_2()
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .child(section_heading(
                    t,
                    tr(m::CustomUploaderSettingsWindow_BodyType),
                ))
                .child(action_button(
                    t,
                    move || body_name(body_kind()),
                    ActionVariant::Secondary,
                    move || ui.body_open.set(!ui.body_open.get_untracked()),
                )),
        )
        .child(when(
            move || ui.body_open.get(),
            move || {
                let mut chips = view().flex_row().flex_wrap().gap_1();
                for b_val in BODIES {
                    chips = chips.child(choice_chip(
                        t,
                        body_name(b_val),
                        move || body_kind() == b_val,
                        move || {
                            ui.edit_selected(|i| i.body = b_val);
                            ui.body_open.set(false);
                        },
                    ));
                }
                chips
            },
        ));

    let args_panel = when(
        move || {
            matches!(
                body_kind(),
                CustomUploaderBody::MultipartFormData | CustomUploaderBody::FormURLEncoded
            )
        },
        move || {
            view()
                .gap_3()
                .child(kv_editor_card(
                    t,
                    ui,
                    KvMap::Arguments,
                    tr(m::CustomUploaderSettingsWindow_Arguments),
                ))
                .child(when(
                    move || body_kind() == CustomUploaderBody::MultipartFormData,
                    move || {
                        card(t)
                            .gap_2()
                            .child(section_heading(
                                t,
                                tr(m::CustomUploaderSettingsWindow_UploadedFile),
                            ))
                            .child(syntax_row(
                                t,
                                ui,
                                tr(m::CustomUploaderSettingsWindow_FileFormName),
                                SyntaxTarget::FileFormName,
                                move || {
                                    ui.current_item()
                                        .map(|i| i.file_form_name)
                                        .unwrap_or_default()
                                },
                                move |v| ui.edit_selected(|i| i.file_form_name = v),
                            ))
                            .child(hint_text(t, || {
                                tr(m::CustomUploaderSettingsWindow_FileFormNameDescription)
                                    .to_owned()
                            }))
                    },
                ))
        },
    );

    let data_panel = when(
        move || {
            matches!(
                body_kind(),
                CustomUploaderBody::JSON | CustomUploaderBody::XML
            )
        },
        move || {
            let format_json = move |pretty: bool| {
                let txt = ui
                    .current_item_untracked()
                    .map(|i| i.data)
                    .unwrap_or_default();
                match serde_json::from_str::<serde_json::Value>(&txt) {
                    Ok(v) => {
                        let out = if pretty {
                            serde_json::to_string_pretty(&v).unwrap_or(txt)
                        } else {
                            v.to_string()
                        };
                        ui.edit_selected(|i| i.data = out);
                    }
                    Err(e) => ui.status.set(e.to_string()),
                }
            };
            card(t)
                .gap_2()
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(section_heading(
                            t,
                            tr(m::CustomUploaderSettingsWindow_RequestData),
                        ))
                        .child(
                            view()
                                .flex_row()
                                .gap_1()
                                .child(action_button(
                                    t,
                                    tr(m::CustomUploaderSettingsWindow_InsertSyntaxToken),
                                    ActionVariant::Secondary,
                                    move || {
                                        ui.open_syntax.set(
                                            if ui.open_syntax.get_untracked()
                                                == Some(SyntaxTarget::BodyData)
                                            {
                                                None
                                            } else {
                                                Some(SyntaxTarget::BodyData)
                                            },
                                        );
                                    },
                                ))
                                .child(action_button(
                                    t,
                                    tr(m::CustomUploaderSettingsWindow_Beautify),
                                    ActionVariant::Secondary,
                                    move || format_json(true),
                                ))
                                .child(when(
                                    move || body_kind() == CustomUploaderBody::JSON,
                                    move || {
                                        action_button(
                                            t,
                                            tr(m::CustomUploaderSettingsWindow_Minify),
                                            ActionVariant::Secondary,
                                            move || format_json(false),
                                        )
                                    },
                                )),
                        ),
                )
                .child(when(
                    move || ui.open_syntax.get() == Some(SyntaxTarget::BodyData),
                    move || {
                        let mut chips = view()
                            .flex_row()
                            .flex_wrap()
                            .gap_1()
                            .p_2()
                            .bg(move || t.bg_main());
                        for entry in SyntaxTarget::BodyData.tokens() {
                            let tok = entry.token;
                            chips = chips.child(
                                button()
                                    .on_press(move || {
                                        ui.insert_syntax_token(SyntaxTarget::BodyData, tok)
                                    })
                                    .px_2()
                                    .py_1()
                                    .rounded(px(4.0))
                                    .bg(move || t.control_bg())
                                    .child(
                                        text(tok).text_size(px(11.0)).text_color(move || t.text()),
                                    ),
                            );
                        }
                        chips
                    },
                ))
                .child(
                    input()
                        .value(move || ui.current_item().map(|i| i.data).unwrap_or_default())
                        .on_change(move |v: &str| ui.edit_selected(|i| i.data = v.to_owned()))
                        .multiline(true)
                        .h(px(220.0))
                        .p_2()
                        .rounded(px(4.0))
                        .bg(move || t.control_bg())
                        .border_1()
                        .border_color(move || t.control_border())
                        .text_color(move || t.text()),
                )
        },
    );

    let empty_panel = when(
        move || {
            matches!(
                body_kind(),
                CustomUploaderBody::None | CustomUploaderBody::Binary
            )
        },
        move || {
            card(t).child(hint_text(t, || {
                tr(m::CustomUploaderSettingsWindow_NoAdditionalBodyFields).to_owned()
            }))
        },
    );

    view()
        .gap_3()
        .child(body_card)
        .child(args_panel)
        .child(data_panel)
        .child(empty_panel)
}

fn render_response_section(t: ShareXTheme, ui: CustomUi) -> View {
    view()
        .gap_3()
        .child(
            card(t)
                .gap_2()
                .child(syntax_row(
                    t,
                    ui,
                    tr(m::CustomUploaderSettingsWindow_ResultURL),
                    SyntaxTarget::ResultUrl,
                    move || ui.current_item().map(|i| i.url).unwrap_or_default(),
                    move |v| ui.edit_selected(|i| i.url = v),
                ))
                .child(view().flex_row().justify_end().child(action_button(
                    t,
                    tr(m::CustomUploaderSettingsWindow_TestURLSyntaxButton),
                    ActionVariant::Secondary,
                    move || ui.open_syntax_test(),
                ))),
        )
        .child(card(t).child(syntax_row(
            t,
            ui,
            tr(m::CustomUploaderSettingsWindow_ThumbnailURL),
            SyntaxTarget::ThumbnailUrl,
            move || {
                ui.current_item()
                    .map(|i| i.thumbnail_url)
                    .unwrap_or_default()
            },
            move |v| ui.edit_selected(|i| i.thumbnail_url = v),
        )))
        .child(card(t).child(syntax_row(
            t,
            ui,
            tr(m::CustomUploaderSettingsWindow_DeletionURL),
            SyntaxTarget::DeletionUrl,
            move || {
                ui.current_item()
                    .map(|i| i.deletion_url)
                    .unwrap_or_default()
            },
            move |v| ui.edit_selected(|i| i.deletion_url = v),
        )))
        .child(card(t).child(syntax_row(
            t,
            ui,
            tr(m::CustomUploaderSettingsWindow_ErrorMessage),
            SyntaxTarget::ErrorMessage,
            move || {
                ui.current_item()
                    .map(|i| i.error_message)
                    .unwrap_or_default()
            },
            move |v| ui.edit_selected(|i| i.error_message = v),
        )))
}

fn render_test_section(t: ShareXTheme, ui: CustomUi) -> View {
    let mut grid = view().gap_2();
    for pair in KINDS.chunks(2) {
        let mut row = view().flex_row().flex_wrap().gap_2();
        for &kind in pair {
            let enabled = move || {
                !ui.testing.get()
                    && ui
                        .current_item()
                        .is_some_and(|i| i.destination_type.contains(kind))
            };
            row = row.child(
                card(t).flex_1().child(
                    view()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(text(kind_name(kind)).text_size(px(13.0)).text_color(move || t.text()))
                        .child(view().opacity(move || if enabled() { 1.0_f32 } else { 0.45_f32 }).child(
                            action_button(
                                t,
                                format!("{}: {}", kind_name(kind), tr(m::CustomUploaderSettingsWindow_Test)),
                                ActionVariant::Primary,
                                move || {
                                    if !enabled() {
                                        return;
                                    }
                                    if kind == Dest::TextUploader {
                                        ui.text_prompt
                                            .set(tr(m::CustomUploaderSettingsWindow_TextUploadSample).to_owned());
                                        ui.modal.set(Some(CustomModal::TextPrompt));
                                    } else {
                                        ui.run_test(kind, None);
                                    }
                                },
                            ),
                        )),
                ),
            );
        }
        grid = grid.child(row);
    }

    grid.child(when(
        move || ui.last_result.with(Option::is_some),
        move || {
            card(t).child(
                text(move || {
                    ui.last_result
                        .with(|r| r.as_ref().map(|(_, s)| s.clone()).unwrap_or_default())
                })
                .text_size(px(12.0))
                .text_color(move || {
                    let ok = ui
                        .last_result
                        .with(|r| r.as_ref().is_some_and(|(ok, _)| *ok));
                    if ok {
                        t.palette().task_continue_border.to_hsla()
                    } else {
                        t.palette().task_cancel_border.to_hsla()
                    }
                }),
            )
        },
    ))
}

fn render_modals(t: ShareXTheme, ui: CustomUi) -> impl IntoElement {
    when(
        move || ui.modal.get().is_some(),
        move || match ui.modal.get() {
            Some(CustomModal::ClearConfirm) => card(t)
                .gap_2()
                .child(section_heading(
                    t,
                    tr(m::CustomUploaderSettingsWindow_ConfirmationTitle),
                ))
                .child(hint_text(t, || {
                    tr(m::CustomUploaderSettingsWindow_ClearConfirmation).to_owned()
                }))
                .child(
                    view()
                        .flex_row()
                        .justify_end()
                        .gap_2()
                        .child(action_button(
                            t,
                            tr(a::MessageBox_No),
                            ActionVariant::Secondary,
                            move || {
                                ui.modal.set(None);
                            },
                        ))
                        .child(action_button(
                            t,
                            tr(a::MessageBox_Yes),
                            ActionVariant::Primary,
                            move || {
                                ui.clear_all_confirmed();
                            },
                        )),
                ),
            Some(CustomModal::Defaults) => {
                let mut rows = view().gap_2();
                for (k_idx, kind) in KINDS.into_iter().enumerate() {
                    rows = rows.child(
                        view()
                            .gap_1()
                            .child(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .child(
                                        text(kind_name(kind))
                                            .text_size(px(13.0))
                                            .text_color(move || t.text()),
                                    )
                                    .child(action_button(
                                        t,
                                        move || {
                                            ui.uploaders.with(|cfg| {
                                                let idx = usize::try_from(default_index(cfg, kind))
                                                    .unwrap_or(0);
                                                cfg.custom_uploaders_list
                                                    .get(idx)
                                                    .map(|u| u.display_name())
                                                    .unwrap_or_default()
                                            })
                                        },
                                        ActionVariant::Secondary,
                                        move || {
                                            ui.default_open.set(
                                                if ui.default_open.get_untracked() == Some(k_idx) {
                                                    None
                                                } else {
                                                    Some(k_idx)
                                                },
                                            );
                                        },
                                    )),
                            )
                            .child(when(
                                move || ui.default_open.get() == Some(k_idx),
                                move || {
                                    each(
                                        move || {
                                            ui.uploaders.with(|cfg| {
                                                cfg.custom_uploaders_list
                                                    .iter()
                                                    .enumerate()
                                                    .map(|(i, u)| (i, u.display_name()))
                                                    .collect::<Vec<_>>()
                                            })
                                        },
                                        |(i, n)| format!("{i}:{n}"),
                                        move |item, _| {
                                            let (u_idx, u_name) = item.get_untracked();
                                            choice_chip(
                                                t,
                                                u_name,
                                                move || {
                                                    ui.uploaders.with(|cfg| {
                                                        default_index(cfg, kind) == u_idx as i32
                                                    })
                                                },
                                                move || {
                                                    ui.make_default(kind, u_idx);
                                                    ui.default_open.set(None);
                                                },
                                            )
                                        },
                                    )
                                },
                            )),
                    );
                }
                card(t)
                    .gap_2()
                    .child(section_heading(
                        t,
                        tr(m::CustomUploaderSettingsWindow_DefaultUploaders),
                    ))
                    .child(hint_text(t, || {
                        tr(m::CustomUploaderSettingsWindow_DefaultUploadersDescription).to_owned()
                    }))
                    .child(rows)
                    .child(view().flex_row().justify_end().child(action_button(
                        t,
                        tr(m::CustomUploaderSettingsWindow_Close),
                        ActionVariant::Primary,
                        move || {
                            ui.default_open.set(None);
                            ui.modal.set(None);
                        },
                    )))
            }
            Some(CustomModal::SyntaxTest) => card(t)
                .gap_2()
                .child(section_heading(
                    t,
                    tr(m::CustomUploaderSettingsWindow_TestURLSyntax),
                ))
                .child(
                    text(tr(m::CustomUploaderSettingsWindow_ResponseText))
                        .text_size(px(12.0))
                        .text_color(move || t.text_secondary()),
                )
                .child(
                    input()
                        .value(move || ui.syntax_resp.get())
                        .on_change(move |v: &str| ui.syntax_resp.set(v.to_owned()))
                        .multiline(true)
                        .h(px(140.0))
                        .p_2()
                        .rounded(px(4.0))
                        .bg(move || t.control_bg())
                        .border_1()
                        .border_color(move || t.control_border())
                        .text_color(move || t.text()),
                )
                .child(syntax_row(
                    t,
                    ui,
                    tr(m::CustomUploaderSettingsWindow_URLSyntax),
                    SyntaxTarget::SyntaxTest,
                    move || ui.syntax_expr.get(),
                    move |v| ui.syntax_expr.set(v),
                ))
                .child(
                    text(tr(m::CustomUploaderSettingsWindow_Result))
                        .text_size(px(12.0))
                        .text_color(move || t.text_secondary()),
                )
                .child(
                    card(t).child(
                        text(move || {
                            let info = ResponseInfo {
                                text: ui.syntax_resp.get(),
                                ..ui.syntax_info.with(Clone::clone)
                            };
                            syntax_test_result(&info, &ui.syntax_expr.get())
                        })
                        .text_size(px(12.0))
                        .text_color(move || t.text()),
                    ),
                )
                .child(view().flex_row().justify_end().child(action_button(
                    t,
                    tr(m::CustomUploaderSettingsWindow_Close),
                    ActionVariant::Primary,
                    move || {
                        ui.open_syntax.set(None);
                        ui.modal.set(None);
                    },
                ))),
            Some(CustomModal::TextPrompt) => card(t)
                .gap_2()
                .child(section_heading(t, tr(u::TextUploadWindow_Text_upload)))
                .child(
                    input()
                        .value(move || ui.text_prompt.get())
                        .on_change(move |v: &str| ui.text_prompt.set(v.to_owned()))
                        .multiline(true)
                        .h(px(100.0))
                        .p_2()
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
                        .gap_2()
                        .child(action_button(
                            t,
                            tr(u::TextUploadWindow_Cancel),
                            ActionVariant::Secondary,
                            move || {
                                ui.modal.set(None);
                                ui.status.set(
                                    tr(m::CustomUploaderSettingsWindow_TestCancelled).to_owned(),
                                );
                            },
                        ))
                        .child(action_button(
                            t,
                            tr(u::TextUploadWindow_Upload),
                            ActionVariant::Primary,
                            move || {
                                let txt = ui.text_prompt.get_untracked();
                                ui.modal.set(None);
                                ui.run_test(Dest::TextUploader, Some(txt));
                            },
                        )),
                ),
            None => view(),
        },
    )
}

/// Full Custom uploader settings view (`MainView::CustomUploaderSettings`).
pub(crate) fn custom_uploader_settings_view(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let ui = CustomUi::new(store, store.destination_uploaders());

    let header = section_heading(t, tr(m::CustomUploaderSettingsWindow_Title));

    let editor = when(
        move || ui.current_item().is_some(),
        move || {
            let mut tab_bar = view().flex_row().flex_wrap().gap_1();
            for n in 0..5 {
                tab_bar = tab_bar.child(view().w(px(140.0)).child(nav_item(
                    t,
                    section_title(n),
                    section_icon(n),
                    false,
                    move || ui.section.get() == n,
                    move || {
                        ui.section.set(n);
                        ui.open_syntax.set(None);
                        ui.method_open.set(false);
                        ui.body_open.set(false);
                    },
                )));
            }
            view()
                .gap_3()
                .child(
                    card(t)
                        .gap_1()
                        .child(section_heading(t, move || {
                            ui.current_item()
                                .map(|i| i.display_name())
                                .unwrap_or_default()
                        }))
                        .child(hint_text(t, move || {
                            ui.current_item()
                                .map(|i| sharex_uploaders::url::host_name(&i.request_url))
                                .unwrap_or_default()
                        })),
                )
                .child(tab_bar)
                .child(when(
                    move || ui.section.get() == 0,
                    move || render_overview_section(t, ui),
                ))
                .child(when(
                    move || ui.section.get() == 1,
                    move || render_request_section(t, ui),
                ))
                .child(when(
                    move || ui.section.get() == 2,
                    move || render_body_section(t, ui),
                ))
                .child(when(
                    move || ui.section.get() == 3,
                    move || render_response_section(t, ui),
                ))
                .child(when(
                    move || ui.section.get() == 4,
                    move || render_test_section(t, ui),
                ))
        },
    );

    let empty_editor = when(
        move || ui.current_item().is_none(),
        move || {
            card(t).child(hint_text(t, || {
                tr(m::CustomUploaderSettingsWindow_SelectUploaderToEdit).to_owned()
            }))
        },
    );

    let status_bar = card(t).child(
        text(move || ui.status.get())
            .text_size(px(12.0))
            .text_color(move || t.text()),
    );

    view()
        .flex_1()
        .gap_3()
        .child(header)
        .child(render_modals(t, ui))
        .child(
            scroll().flex_1().child(
                view()
                    .flex_row()
                    .items_start()
                    .gap_4()
                    .child(render_library_sidebar(t, ui))
                    .child(view().flex_1().gap_3().child(editor).child(empty_editor)),
            ),
        )
        .child(status_bar)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removing_a_selected_uploader_selects_the_last_one() {
        assert_eq!(fix_selection(0, 0, 1), 1);
        assert_eq!(fix_selection(2, 0, 1), 1);
        assert_eq!(fix_selection(0, 1, 1), 0);
    }

    #[test]
    fn duplicate_names_are_marked_only_when_repeated_and_non_empty() {
        let keys: Vec<String> = ["a", "b", "a", "", "", "A", "b "]
            .iter()
            .map(|k| k.to_string())
            .collect();
        assert_eq!(
            duplicate_keys(&keys),
            [true, false, true, false, false, false, false]
        );
    }

    #[test]
    fn syntax_test_parses_json_response_and_reports_syntax_errors() {
        let info = syntax_test_response(None);
        assert_eq!(
            syntax_test_result(&info, "{json:data.link}"),
            "https://example.com/image.png"
        );
        assert!(
            syntax_test_result(&info, "{unknown:foo}")
                .contains(tr(m::CustomUploaderSettingsWindow_Error))
        );
        assert_eq!(syntax_test_result(&info, ""), "");
    }

    #[test]
    fn update_folder_rewrites_only_readable_sxcu_files() {
        let dir = crate::test_support::temp_dir("custom-uploader-update-folder");
        std::fs::write(
            dir.join("old.SXCU"),
            r#"{"Version":"13.0.0","Name":"Old","DestinationType":"ImageUploader","RequestURL":"https://example.com/upload?key=1","URL":"$json:url$"}"#,
        )
        .unwrap();
        std::fs::write(dir.join("broken.sxcu"), "not json").unwrap();
        assert_eq!(update_folder(&dir), 1);
        let updated =
            CustomUploaderItem::from_json(&std::fs::read_to_string(dir.join("old.SXCU")).unwrap())
                .unwrap();
        assert_eq!(updated.url, "{json:url}");
    }
}
