//! NSH Destination instances & routes window (`destination_routes.rs`) (#2009):
//! all 4 tabs (`Destination instances`, `File type routes`, `Extension routes`, `Migration`),
//! with shared FTP/S3 specialized forms, generic `destination_form` editor, raw JSON toggle,
//! sealed credentials, per-instance OAuth, live explain, and legacy migration.

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use nsh_base::{button, input};
use nsh_core::{
    element::desktop::window as app_window,
    geometry::{px, size},
    prelude::*,
};
use serde_json::{Map, Value};
use sharex_icons::app as i;
use sharex_l10n::{Key, main as m, tr, uploaders as s};
use sharex_nsh_ui::{
    ActionVariant, Rgba8Ext, ShareXTheme, action_button, card, choice_chip, nav_item,
    section_heading, setting_toggle_row,
};
use sharex_uploaders::{
    DataKind, Destinations, Job, UploaderService, UploadersConfig,
    custom::CustomUploaderItem,
    instance_oauth::{self, SignedIn},
    instances::{self, FileTypeRef, MigrationReport, PremadeFileType, migrate_from_legacy},
    routes::{
        CUSTOM_TARGET_PREFIX, FileTypeRouteTable, INSTANCE_TARGET_PREFIX, RouteOutcome,
        RouteSource, RouteTarget, normalize_extension, resolve_upload_route_for_task,
    },
};

use crate::{
    destination_accounts::open_browser_url,
    destination_form::{
        FieldKind, FormField, RawInput, apply_form, form_fields, form_fields_for_uploader,
        raw_input_of, secret_edited,
    },
    destination_ftp_view::{self as ftp_view, FtpTestHook, TestRequest},
    destination_s3_view as s3_view,
    oauth_listener_window::OAuthListenerState,
    settings_task::hint_text,
    settings_task::text_box,
    store::{AppStore, MainView},
    store_settings::{
        LocalSlot, config_dir, headless, known_hosts_path, load_app_config, secret_store,
    },
};

pub(crate) const TAB_INSTANCES: usize = 0;
pub(crate) const TAB_FILE_TYPE_ROUTES: usize = 1;
pub(crate) const TAB_EXTENSION_ROUTES: usize = 2;
pub(crate) const TAB_MIGRATION: usize = 3;

const TABS: [(Key, &str); 4] = [
    (m::DestinationRoutesWindow_DestinationInstances, i::SERVER),
    (m::DestinationRoutesWindow_FileTypeRoutes, i::DESTINATIONS),
    (m::DestinationRoutesWindow_ExtensionRoutes, i::FILTER),
    (m::DestinationRoutesWindow_Migration, i::DOWNLOAD),
];

const SIGN_IN_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(180);

pub(crate) fn fill(key: Key, args: &[&str]) -> String {
    let template = tr(key);
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        rest = &rest[open..];
        let arg = rest
            .find('}')
            .and_then(|close| Some((close, args.get(rest[1..close].parse::<usize>().ok()?)?)));
        match arg {
            Some((close, arg)) => {
                out.push_str(arg);
                rest = &rest[close + 1..];
            }
            None => {
                out.push('{');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

pub(crate) fn premade_name(ft: PremadeFileType) -> &'static str {
    tr(match ft {
        PremadeFileType::Images => m::DestinationRoutesWindow_FileTypeImages,
        PremadeFileType::Videos => m::DestinationRoutesWindow_FileTypeVideos,
        PremadeFileType::Audio => m::DestinationRoutesWindow_FileTypeAudio,
        PremadeFileType::Text => m::DestinationRoutesWindow_FileTypeText,
        PremadeFileType::Documents => m::DestinationRoutesWindow_FileTypeDocuments,
        PremadeFileType::Archives => m::DestinationRoutesWindow_FileTypeArchives,
        PremadeFileType::OtherFiles => m::DestinationRoutesWindow_FileTypeOtherFiles,
    })
}

pub(crate) fn file_type_name(table: &FileTypeRouteTable, ft: &FileTypeRef) -> String {
    match ft {
        FileTypeRef::Premade(pm) => premade_name(*pm).to_string(),
        FileTypeRef::Custom(_) => table.file_type_name(ft),
    }
}

pub(crate) fn premade_extension_preview(ft: PremadeFileType) -> String {
    let exts = ft.extensions();
    if exts.is_empty() {
        return tr(m::DestinationRoutesWindow_CatchAllExtensions).into();
    }
    let shown: Vec<String> = exts.iter().take(10).map(|e| format!(".{e}")).collect();
    if exts.len() > 10 {
        fill(
            m::DestinationRoutesWindow_MoreExtensions,
            &[&shown.join(", "), &(exts.len() - 10).to_string()],
        )
    } else {
        shown.join(", ")
    }
}

pub(crate) fn service_kind(svc: UploaderService) -> &'static str {
    tr(match svc {
        UploaderService::Image(_) => m::DestinationRoutesWindow_KindImage,
        UploaderService::Text(_) => m::DestinationRoutesWindow_KindText,
        UploaderService::File(_) => m::DestinationRoutesWindow_KindFile,
    })
}

pub(crate) fn parse_extension_list(raw: &str) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    for token in raw.split(|c: char| c == ',' || c == ';' || c.is_whitespace()) {
        let trimmed = token.trim();
        if trimmed.is_empty() {
            continue;
        }
        let norm = normalize_extension(trimmed)
            .ok_or_else(|| fill(m::DestinationRoutesWindow_InvalidExtension, &[trimmed]))?;
        if !out.contains(&norm) {
            out.push(norm);
        }
    }
    if out.is_empty() {
        return Err(tr(m::DestinationRoutesWindow_NoExtension).into());
    }
    Ok(out)
}

pub(crate) fn parse_instance_settings_json(raw: &str) -> Result<Value, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(Value::Object(Map::new()));
    }
    let val: Value = serde_json::from_str(trimmed)
        .map_err(|e| fill(m::DestinationRoutesWindow_InvalidJson, &[&e.to_string()]))?;
    if !val.is_object() {
        return Err(tr(m::DestinationRoutesWindow_SettingsNotObject).into());
    }
    Ok(val)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TargetOption {
    pub key: String,
    pub label: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct UploaderKindOption {
    id: String,
    label: String,
}

fn build_uploader_kind_options() -> Vec<UploaderKindOption> {
    let mut out = Vec::new();
    for svc in UploaderService::all() {
        let id = svc.identifier().to_string();
        if !out
            .iter()
            .any(|o: &UploaderKindOption| o.id.eq_ignore_ascii_case(&id))
        {
            let kind = service_kind(svc);
            out.push(UploaderKindOption {
                id,
                label: format!("{} [{kind}]", svc.service_name()),
            });
        }
    }
    if !out
        .iter()
        .any(|o| o.id.eq_ignore_ascii_case("CustomUploader"))
    {
        out.push(UploaderKindOption {
            id: "CustomUploader".into(),
            label: tr(m::DestinationRoutesWindow_CustomUploaderAll).into(),
        });
    }
    out
}

pub(crate) fn build_target_options(
    table: &FileTypeRouteTable,
    uploaders: &UploadersConfig,
) -> Vec<TargetOption> {
    let mut options = Vec::new();
    for inst in &table.instances {
        let ext_label = sharex_uploaders::extensions::display_name(&inst.uploader);
        let svc_label = UploaderService::from_identifier(&inst.uploader)
            .map(|s| s.service_name())
            .or(ext_label.as_deref())
            .unwrap_or(&inst.uploader);
        options.push(TargetOption {
            key: format!("{INSTANCE_TARGET_PREFIX}{}", inst.id),
            label: fill(
                m::DestinationRoutesWindow_TargetInstance,
                &[&inst.name, svc_label],
            ),
        });
    }
    for svc in UploaderService::all() {
        options.push(TargetOption {
            key: svc.identifier().to_string(),
            label: format!("{} [{}]", svc.service_name(), service_kind(svc)),
        });
    }
    for CustomUploaderItem { name, .. } in &uploaders.custom_uploaders_list {
        let trimmed = name.trim();
        if !trimmed.is_empty() {
            options.push(TargetOption {
                key: format!("{CUSTOM_TARGET_PREFIX}{trimmed}"),
                label: fill(m::DestinationRoutesWindow_TargetCustom, &[trimmed]),
            });
        }
    }
    options
}

pub(crate) fn explain_filename_summary(
    file_name: &str,
    table: &FileTypeRouteTable,
    uploaders: &UploadersConfig,
    dests: &Destinations,
) -> (bool, String, String) {
    let trimmed = file_name.trim();
    if trimmed.is_empty() {
        return (
            true,
            tr(m::DestinationRoutesWindow_TestEmpty).into(),
            String::new(),
        );
    }
    match resolve_upload_route_for_task(
        uploaders,
        dests,
        table,
        &[],
        &[],
        None,
        DataKind::File,
        trimmed,
    ) {
        RouteOutcome::Resolved(res) => {
            let source = match &res.source {
                RouteSource::ExplicitOverride => {
                    tr(m::DestinationRoutesWindow_SourceExplicitOverride).to_string()
                }
                RouteSource::TaskOverride { file_type } => {
                    fill(m::DestinationRoutesWindow_SourceTaskOverride, &[file_type])
                }
                RouteSource::FileTypeRoute { extension } => fill(
                    m::DestinationRoutesWindow_SourceExtensionOverride,
                    &[extension],
                ),
                RouteSource::DestinationRoute { file_type } => {
                    fill(m::DestinationRoutesWindow_SourceFileTypeRoute, &[file_type])
                }
                RouteSource::LegacyUploaderFilter { uploader } => fill(
                    m::DestinationRoutesWindow_SourceLegacyUploaderFilter,
                    &[uploader],
                ),
                RouteSource::CategoryDefault(_) => {
                    tr(m::DestinationRoutesWindow_SourceCategoryDefault).to_string()
                }
            };
            let headline = format!("{} -> {}", trimmed, res.target.display_name());
            let detail = fill(
                m::DestinationRoutesWindow_TestDetail,
                &[&source, &res.rule_description, &res.target.describe()],
            );
            (true, headline, detail)
        }
        RouteOutcome::BrokenRoute {
            extension,
            missing_target,
        } => (
            false,
            fill(
                m::DestinationRoutesWindow_BrokenRoute,
                &[&extension, &missing_target],
            ),
            tr(m::DestinationRoutesWindow_BrokenRouteDetail).into(),
        ),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StatusKind {
    Info,
    Success,
    Error,
}

#[derive(Clone)]
enum PendingSignIn {
    OAuth2(Box<instance_oauth::PendingCode>),
    OAuth1(Box<instance_oauth::PendingOAuth1>),
}

enum CompletedSignIn {
    OAuth2(SignedIn),
    OAuth1(instance_oauth::SignedInOAuth1),
}

impl CompletedSignIn {
    fn who(&self) -> &str {
        match self {
            Self::OAuth2(s) => &s.who,
            Self::OAuth1(s) => &s.who,
        }
    }
}

#[derive(Clone)]
struct FormEditorState {
    base: Value,
    fields: Vec<FormField>,
    raw: Vec<RawInput>,
    unsupported: Vec<String>,
    s3_seeded: Option<Vec<(String, Value)>>,
    ftp: Option<(Vec<(String, Value)>, Value)>,
}

impl FormEditorState {
    fn build(stored: &Value, uploader: &str) -> Self {
        if ftp_view::is_ftp(uploader)
            && let Some((flat, seeded)) = ftp_view::flatten(stored)
        {
            let (fields, unsupported) = form_fields(&flat, &[]);
            let raw = fields.iter().map(raw_input_of).collect();
            return Self {
                base: flat,
                fields,
                raw,
                unsupported,
                s3_seeded: None,
                ftp: Some((seeded, stored.clone())),
            };
        }
        if s3_view::is_s3(uploader) {
            let (seeded_val, added) = s3_view::seed(stored);
            let (fields, unsupported) = form_fields(&seeded_val, &[]);
            let raw = fields.iter().map(raw_input_of).collect();
            return Self {
                base: seeded_val,
                fields,
                raw,
                unsupported,
                s3_seeded: Some(added),
                ftp: None,
            };
        }
        let (fields, unsupported) = form_fields_for_uploader(stored, uploader);
        let raw = fields.iter().map(raw_input_of).collect();
        Self {
            base: stored.clone(),
            fields,
            raw,
            unsupported,
            s3_seeded: None,
            ftp: None,
        }
    }

    fn has_unapplied_secret(&self) -> bool {
        secret_edited(&self.fields, &self.raw)
    }

    fn edited_settings(&self) -> Result<Value, String> {
        let mut raw = self.raw.clone();
        for (field, now) in self.fields.iter().zip(raw.iter_mut()) {
            if field.key == "MultipartConcurrency"
                && *now != raw_input_of(field)
                && let RawInput::Text(text) = now
                && let Ok(n) = text.trim().parse::<i64>()
            {
                *text = s3_view::clamp_concurrency(n).to_string();
            }
        }
        let mut edited = apply_form(&self.base, &self.fields, &raw)?;
        if let Some(added) = &self.s3_seeded {
            s3_view::strip_seeded(&mut edited, added);
        }
        if let Some((seeded, outer)) = &self.ftp {
            s3_view::strip_seeded(&mut edited, seeded);
            edited = ftp_view::wrap(outer, edited);
        }
        Ok(edited)
    }
}

#[derive(Clone, Copy)]
pub(crate) struct RoutesUi {
    store: AppStore,
    pub(crate) table: LocalSlot<FileTypeRouteTable>,
    pub(crate) uploaders: LocalSlot<UploadersConfig>,
    pub(crate) status: Signal<(StatusKind, String)>,
    pub(crate) selected_id: Signal<Option<String>>,
    json_view: Signal<bool>,
    json_draft: Signal<String>,
    form_state: LocalSlot<Option<FormEditorState>>,
    flat_obj: LocalSlot<Value>,
    s3_ep_choice: Signal<Option<usize>>,
    new_inst_name: Signal<String>,
    new_inst_uploader: Signal<String>,
    rename_draft: Signal<String>,
    replacement_id: Signal<Option<String>>,
    sign_in: LocalSlot<Option<(String, Arc<AtomicBool>)>>,
    pending_code: LocalSlot<Option<(String, PendingSignIn)>>,
    code_draft: Signal<String>,
    pub(crate) oauth_listener: OAuthListenerState,
    account_signed_in: Signal<bool>,
    ftp_running: Signal<bool>,
    ftp_result: Signal<Option<(bool, String)>>,
    ext_input: Signal<String>,
    ext_target: Signal<String>,
    ext_filter: Signal<String>,
    test_file: Signal<String>,
    add_route_ft: Signal<Option<String>>,
    add_route_inst: Signal<Option<String>>,
    custom_name: Signal<String>,
    custom_exts: Signal<String>,
    migration_preview: LocalSlot<Option<MigrationReport>>,
}

impl RoutesUi {
    pub(crate) fn new(store: AppStore) -> Self {
        let initial_tb = store.routes_snapshot();
        let kinds = build_uploader_kind_options();
        let first_id = initial_tb.instances.first().map(|i| i.id.clone());
        let ui = Self {
            store,
            table: LocalSlot::new(initial_tb),
            uploaders: LocalSlot::new(store.destination_uploaders()),
            status: signal((
                StatusKind::Info,
                tr(m::DestinationRoutesWindow_StatusIntro).to_owned(),
            )),
            selected_id: signal(None),
            json_view: signal(false),
            json_draft: signal(String::new()),
            form_state: LocalSlot::new(None),
            flat_obj: LocalSlot::new(Value::Object(Map::new())),
            s3_ep_choice: signal(None),
            new_inst_name: signal(String::new()),
            new_inst_uploader: signal(kinds.first().map_or_else(String::new, |k| k.id.clone())),
            rename_draft: signal(String::new()),
            replacement_id: signal(None),
            sign_in: LocalSlot::new(None),
            pending_code: LocalSlot::new(None),
            code_draft: signal(String::new()),
            oauth_listener: OAuthListenerState::new(),
            account_signed_in: signal(false),
            ftp_running: signal(false),
            ftp_result: signal(None),
            ext_input: signal(String::new()),
            ext_target: signal(String::new()),
            ext_filter: signal(String::new()),
            test_file: signal(String::new()),
            add_route_ft: signal(None),
            add_route_inst: signal(None),
            custom_name: signal(String::new()),
            custom_exts: signal(String::new()),
            migration_preview: LocalSlot::new(None),
        };
        if let Some(id) = first_id {
            ui.load_instance(Some(id));
        }
        ui
    }

    pub(crate) fn refresh_table(&self) {
        let snap = self.store.route_store.with(|rs| rs.snapshot());
        self.table.set(snap);
    }

    /// Reloads the route table from the underlying store and reconciles `selected_id`
    /// so external edits (such as closing the `Edit routes...` modal) stay in sync.
    pub(crate) fn reload_from_store(&self) {
        let snap = self.store.route_store.with(|rs| rs.snapshot());
        let next_id =
            reconcile_selected_instance(&snap, self.selected_id.get_untracked().as_deref());
        self.load_instance(next_id);
    }

    pub(crate) fn update_routes<R>(
        &self,
        f: impl FnOnce(&mut FileTypeRouteTable) -> Result<R, String>,
    ) -> Result<R, String> {
        let result = self.store.route_store.with(|rs| rs.update(f));
        if result.is_ok() {
            self.store.bump_routes();
        }
        result
    }

    pub(crate) fn load_instance(&self, id_opt: Option<String>) {
        let tb = self.store.route_store.with(|rs| rs.snapshot());
        self.table.set(tb.clone());
        self.selected_id.set(id_opt.clone());
        self.ftp_result.set(None);
        self.ftp_running.set(false);
        self.s3_ep_choice.set(None);
        let Some(id) = id_opt else {
            self.rename_draft.set(String::new());
            self.json_draft.set("{}".into());
            self.form_state.set(None);
            self.replacement_id.set(None);
            self.account_signed_in.set(false);
            return;
        };
        let Some(inst) = tb.instance_by_id(&id).cloned() else {
            self.selected_id.set(None);
            self.form_state.set(None);
            return;
        };
        self.rename_draft.set(inst.name.clone());
        let json = serde_json::to_string_pretty(&inst.settings).unwrap_or_else(|_| "{}".into());
        self.json_draft.set(json);
        let editor = FormEditorState::build(&inst.settings, &inst.uploader);
        self.flat_obj.set(editor.base.clone());
        self.form_state.set(Some(editor));
        self.json_view.set(false);
        let compat = compatible_replacements(&tb, &id);
        self.replacement_id
            .set(compat.first().map(|c| c.id.clone()));
        let signed = secret_store()
            .map(|sec| instance_oauth::is_signed_in(sec.as_ref(), &inst))
            .unwrap_or(false);
        self.account_signed_in.set(signed);
    }

    fn commit_instance_settings(&self, parsed: Value) -> bool {
        let Some(id) = self.selected_id.get_untracked() else {
            return false;
        };
        let uploader = self.store.route_store.with(|rs| {
            rs.snapshot()
                .instance_by_id(&id)
                .map(|i| i.uploader.clone())
        });
        if let Some(uploader) = uploader
            && let Err(e) = instances::validate_instance_settings(&uploader, &parsed)
        {
            self.status.set((
                StatusKind::Error,
                fill(
                    m::DestinationRoutesWindow_SettingsNotSaved,
                    &[&e.to_string()],
                ),
            ));
            return false;
        }
        let Some(sec) = secret_store() else {
            self.status
                .set((StatusKind::Error, "Secret store unavailable.".into()));
            return false;
        };
        let res = self.update_routes(|tb| {
            let Some(inst) = tb.instances.iter_mut().find(|i| i.id == id) else {
                return Err(tr(m::DestinationRoutesWindow_InstanceGone).into());
            };
            let name = inst.name.clone();
            let mut candidate = inst.clone();
            candidate.settings = parsed.clone();
            instances::seal_instance(sec.as_ref(), &mut candidate, None).map_err(|e| {
                fill(
                    m::DestinationRoutesWindow_CredentialsNotStored,
                    &[&name, &e.to_string()],
                )
            })?;
            let dropped = ftp_view::is_ftp(&candidate.uploader)
                && ftp_view::sealed_secret_dropped(&parsed, &candidate.settings);
            *inst = candidate;
            let mut msg = fill(m::DestinationRoutesWindow_SavedSettings, &[&name]);
            if dropped {
                msg.push(' ');
                msg.push_str(tr(m::DestinationSettingsFtp_SecretCleared));
            }
            Ok(msg)
        });
        match res {
            Ok(msg) => {
                self.load_instance(Some(id));
                self.status.set((StatusKind::Success, msg));
                true
            }
            Err(e) => {
                self.status.set((StatusKind::Error, e));
                false
            }
        }
    }
}

fn reconcile_selected_instance(
    tb: &FileTypeRouteTable,
    current_id: Option<&str>,
) -> Option<String> {
    match current_id {
        Some(id) if tb.instance_by_id(id).is_some() => Some(id.to_owned()),
        _ => tb.instances.first().map(|i| i.id.clone()),
    }
}

fn compatible_replacements(
    tb: &FileTypeRouteTable,
    inst_id: &str,
) -> Vec<instances::DestinationInstance> {
    let referencing: Vec<FileTypeRef> = tb
        .routes
        .iter()
        .filter(|r| r.instance_id == inst_id)
        .map(|r| r.file_type.clone())
        .collect();
    tb.instances
        .iter()
        .filter(|cand| {
            cand.id != inst_id
                && referencing.iter().all(|ft| {
                    instances::instance_compatible_with(cand, ft, &tb.custom_file_types).is_ok()
                })
        })
        .cloned()
        .collect()
}

fn all_file_types(tb: &FileTypeRouteTable) -> Vec<FileTypeRef> {
    let mut out: Vec<FileTypeRef> = tb
        .custom_file_types
        .iter()
        .map(|ct| FileTypeRef::Custom(ct.id.clone()))
        .collect();
    for pm in PremadeFileType::ALL {
        out.push(FileTypeRef::Premade(pm));
    }
    out
}

/// Real modal/auxiliary window for Destination instances & routes (`DestinationRoutesWindow`).
pub(crate) fn destination_routes_window(
    t: ShareXTheme,
    store: AppStore,
    open: Signal<bool>,
    tab: Signal<usize>,
    ui: RoutesUi,
) -> impl IntoElement {
    app_window()
        .id("destination-routes")
        .default_size(size(px(1020.0), px(720.0)))
        .title(move || {
            let _ = store.theme.language.get();
            tr(m::DestinationRoutesWindow_Title)
        })
        .open(move || open.get())
        .on_open_change(move |c| {
            if !c.open {
                open.set(false);
            }
        })
        .content(move || destination_routes_content(t, store, open, tab, ui))
}

fn destination_routes_content(
    t: ShareXTheme,
    store: AppStore,
    open: Signal<bool>,
    tab: Signal<usize>,
    ui: RoutesUi,
) -> View {
    let was_open = LocalSlot::new(false);
    effect(move || {
        let is_open = open.get();
        let prev = was_open.get_untracked();
        was_open.set(is_open);
        if !prev && is_open {
            ui.reload_from_store();
        }
    });

    nsh_core::element::on_key("escape", move |_| {
        open.set(false);
    });

    let header = view()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_3()
        .child(
            view()
                .gap_1()
                .child(section_heading(t, tr(m::DestinationRoutesWindow_Title)))
                .child(hint_text(t, || {
                    tr(m::DestinationRoutesWindow_HeaderHelp).to_owned()
                })),
        )
        .child(
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .child(action_button(
                    t,
                    tr(m::DestinationRoutesWindow_CustomUploaders),
                    ActionVariant::Secondary,
                    move || {
                        open.set(false);
                        store.open_view(MainView::CustomUploaderSettings);
                    },
                ))
                .child(action_button(
                    t,
                    tr(m::HotkeySettingsWindow_Close),
                    ActionVariant::Secondary,
                    move || open.set(false),
                )),
        );

    let mut tab_bar = view().flex_row().flex_wrap().gap_2();
    for (idx, (label, icon_key)) in TABS.iter().enumerate() {
        tab_bar = tab_bar.child(view().w(px(210.0)).child(nav_item(
            t,
            tr(*label),
            *icon_key,
            false,
            move || tab.get() == idx,
            move || tab.set(idx),
        )));
    }

    let status_banner = card(t).child(
        text(move || ui.status.with(|(_, msg)| msg.clone()))
            .text_size(px(12.0))
            .text_color(move || match ui.status.with(|(k, _)| *k) {
                StatusKind::Success => t.palette().task_continue_border.to_hsla(),
                StatusKind::Error => t.palette().task_cancel_border.to_hsla(),
                StatusKind::Info => t.text_secondary(),
            }),
    );

    view()
        .test_id("destination-routes-content")
        .flex_1()
        .bg(move || t.bg_main())
        .p_4()
        .gap_3()
        .child(header)
        .child(tab_bar)
        .child(status_banner)
        .child(
            scroll()
                .flex_1()
                .child(when(
                    move || tab.get() == TAB_INSTANCES,
                    move || instances_tab_view(t, ui),
                ))
                .child(when(
                    move || tab.get() == TAB_FILE_TYPE_ROUTES,
                    move || file_types_tab_view(t, ui),
                ))
                .child(when(
                    move || tab.get() == TAB_EXTENSION_ROUTES,
                    move || extensions_tab_view(t, store, ui),
                ))
                .child(when(
                    move || tab.get() == TAB_MIGRATION,
                    move || migration_tab_view(t, store, tab, ui),
                )),
        )
}

fn instances_tab_view(t: ShareXTheme, ui: RoutesUi) -> View {
    let uploader_open = signal(false);
    let uploader_kinds = build_uploader_kind_options();

    let add_card = card(t)
        .gap_2()
        .child(section_heading(
            t,
            tr(m::DestinationRoutesWindow_AddInstance),
        ))
        .child(action_button(
            t,
            move || {
                let sel = ui.new_inst_uploader.get();
                build_uploader_kind_options()
                    .into_iter()
                    .find(|k| k.id == sel)
                    .map_or(sel, |k| k.label)
            },
            ActionVariant::Secondary,
            move || uploader_open.set(!uploader_open.get_untracked()),
        ))
        .child(when(
            move || uploader_open.get(),
            move || {
                let mut list = view()
                    .gap_1()
                    .p_2()
                    .rounded(px(4.0))
                    .bg(move || t.bg_main());
                for k in &uploader_kinds {
                    let id = k.id.clone();
                    let lbl = k.label.clone();
                    list = list.child(
                        button()
                            .on_press(move || {
                                ui.new_inst_uploader.set(id.clone());
                                uploader_open.set(false);
                            })
                            .px_2()
                            .py_1()
                            .rounded(px(4.0))
                            .child(text(lbl).text_size(px(12.0)).text_color(move || t.text())),
                    );
                }
                list
            },
        ))
        .child(
            input()
                .placeholder(tr(m::DestinationRoutesWindow_InstanceNameWatermark))
                .value(move || ui.new_inst_name.get())
                .on_change(move |v: &str| ui.new_inst_name.set(v.to_owned()))
                .w_full()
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
            tr(m::DestinationRoutesWindow_AddInstance),
            ActionVariant::Primary,
            move || {
                let name = ui.new_inst_name.get_untracked();
                let uploader = ui.new_inst_uploader.get_untracked();
                let uploaders = ui.uploaders.get_untracked();
                let Some(sec) = secret_store() else { return };
                match ui.update_routes(|tb| {
                    tb.add_instance_from_config(
                        &name,
                        &uploader,
                        &uploaders,
                        None,
                        Some(sec.as_ref()),
                    )
                }) {
                    Ok(inst) => {
                        ui.new_inst_name.set(String::new());
                        ui.load_instance(Some(inst.id.clone()));
                        ui.status.set((
                            StatusKind::Success,
                            fill(
                                m::DestinationRoutesWindow_AddedInstance,
                                &[&inst.name, &inst.uploader],
                            ),
                        ));
                    }
                    Err(e) => ui.status.set((StatusKind::Error, e)),
                }
            },
        ));

    let list_card = card(t)
        .gap_1()
        .child(section_heading(
            t,
            tr(m::DestinationRoutesWindow_DestinationInstances),
        ))
        .child(each(
            move || ui.table.with(|tb| tb.instances.clone()),
            |inst| format!("{}:{}:{}", inst.id, inst.name, inst.uploader),
            move |item, _| {
                let inst = item.get_untracked();
                let id = inst.id.clone();
                let id_cmp = id.clone();
                button()
                    .on_press(move || ui.load_instance(Some(id.clone())))
                    .w_full()
                    .px_3()
                    .py_2()
                    .rounded(px(4.0))
                    .bg(move || {
                        if ui.selected_id.get().as_deref() == Some(id_cmp.as_str()) {
                            t.control_bg_hover()
                        } else {
                            Hsla::transparent_black()
                        }
                    })
                    .child(
                        text(format!("{} [{}]", inst.name, inst.uploader))
                            .text_size(px(13.0))
                            .text_color(move || t.text()),
                    )
            },
        ))
        .child(when(
            move || ui.table.with(|tb| tb.instances.is_empty()),
            move || {
                hint_text(t, || {
                    fill(
                        m::DestinationRoutesWindow_NoInstances,
                        &[tr(m::DestinationRoutesWindow_Migration)],
                    )
                })
            },
        ));

    let detail = each(
        move || {
            vec![ui.selected_id.get().map(|id| {
                let name = ui.table.with(|tb| {
                    tb.instance_by_id(&id)
                        .map(|i| i.name.clone())
                        .unwrap_or_default()
                });
                (id, name)
            })]
        },
        |opt| match opt {
            Some((id, name)) => format!("{id}:{name}"),
            None => String::new(),
        },
        move |item, _| {
            let Some((id, _)) = item.get_untracked() else {
                return card(t).child(hint_text(t, || {
                    tr(m::DestinationRoutesWindow_SelectInstanceHint).to_owned()
                }));
            };
            instance_detail_view(t, None, ui, id)
        },
    );

    view()
        .flex_row()
        .gap_4()
        .items_start()
        .child(
            view()
                .w(px(280.0))
                .flex_shrink_0()
                .gap_3()
                .child(add_card)
                .child(list_card),
        )
        .child(view().flex_1().child(detail))
}

pub(crate) fn instance_detail_view(
    t: ShareXTheme,
    store: Option<AppStore>,
    ui: RoutesUi,
    id: String,
) -> View {
    let Some(inst) = ui
        .table
        .with_untracked(|tb| tb.instance_by_id(&id).cloned())
    else {
        return card(t).child(hint_text(t, || {
            tr(m::DestinationRoutesWindow_InstanceGone).to_owned()
        }));
    };

    let inst_id_dup = id.clone();
    let inst_id_ren = id.clone();
    let inst_id_acc = id.clone();
    let inst_id_route = id.clone();
    let inst_id_rem = id.clone();
    let inst_id_compat = id.clone();
    let sid_hint = id.clone();
    let is_remote_browsable = ftp_view::is_ftp(&inst.uploader) || s3_view::is_s3(&inst.uploader);

    let mut out = view().gap_3();

    // Identity
    out = out.child(
        card(t)
            .gap_2()
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(section_heading(
                        t,
                        format!("{} [{}]", inst.name, inst.uploader),
                    ))
                    .child(action_button(
                        t,
                        tr(m::DestinationRoutesWindow_Duplicate),
                        ActionVariant::Secondary,
                        move || {
                            let Some(sec) = secret_store() else { return };
                            match ui.update_routes(|tb| {
                                tb.duplicate_instance(&inst_id_dup, None, Some(sec.as_ref()))
                            }) {
                                Ok(copy) => {
                                    ui.load_instance(Some(copy.id.clone()));
                                    ui.status.set((
                                        StatusKind::Success,
                                        fill(m::DestinationRoutesWindow_Duplicated, &[&copy.name]),
                                    ));
                                }
                                Err(e) => ui.status.set((StatusKind::Error, e)),
                            }
                        },
                    )),
            )
            .child(hint_text(t, move || {
                fill(m::DestinationRoutesWindow_StableId, &[&sid_hint])
            }))
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(text_box(
                        t,
                        Some(260.0),
                        move || ui.rename_draft.get(),
                        move |v| ui.rename_draft.set(v),
                    ))
                    .child(action_button(
                        t,
                        tr(m::DestinationRoutesWindow_Rename),
                        ActionVariant::Secondary,
                        move || {
                            let next_name = ui.rename_draft.get_untracked();
                            match ui
                                .update_routes(|tb| tb.rename_instance(&inst_id_ren, &next_name))
                            {
                                Ok(()) => {
                                    ui.refresh_table();
                                    ui.status.set((
                                        StatusKind::Success,
                                        fill(
                                            m::DestinationRoutesWindow_Renamed,
                                            &[next_name.trim()],
                                        ),
                                    ));
                                }
                                Err(e) => ui.status.set((StatusKind::Error, e)),
                            }
                        },
                    )),
            ),
    );

    // Quick "Assigned file types" routing chips: toggle routing a file type directly to this instance.
    let mut assigned_row = view().flex_row().flex_wrap().gap_1();
    for ft in PremadeFileType::ALL {
        if instances::validate_accepts(&inst.uploader, &inst.settings, &[ft]).is_err() {
            continue;
        }
        let id_click = inst_id_route.clone();
        assigned_row = assigned_row.child(choice_chip(
            t,
            premade_name(ft),
            move || {
                ui.selected_id.with(|sel| {
                    sel.as_deref().is_some_and(|cur| {
                        let target = FileTypeRef::Premade(ft);
                        ui.table.with(|tb| {
                            tb.routes
                                .iter()
                                .any(|r| r.file_type == target && r.instance_id == cur)
                        })
                    })
                })
            },
            move || {
                let ft_ref = FileTypeRef::Premade(ft);
                let ft_label = premade_name(ft);
                let res = ui.update_routes(|tb| {
                    let already = tb
                        .routes
                        .iter()
                        .any(|r| r.file_type == ft_ref && r.instance_id == id_click);
                    if already {
                        let _ = tb.remove_destination_route(&ft_ref);
                        Ok(fill(
                            m::DestinationRoutesWindow_RemovedFileTypeRoute,
                            &[ft_label],
                        ))
                    } else {
                        let inst_name = tb
                            .instance_by_id(&id_click)
                            .map(|i| i.name.clone())
                            .unwrap_or_else(|| id_click.clone());
                        tb.set_destination_route(ft_ref, &id_click)?;
                        Ok(fill(
                            m::DestinationRoutesWindow_Routed,
                            &[ft_label, &inst_name],
                        ))
                    }
                });
                match res {
                    Ok(msg) => {
                        ui.refresh_table();
                        ui.status.set((StatusKind::Success, msg));
                    }
                    Err(e) => ui.status.set((StatusKind::Error, e)),
                }
            },
        ));
    }
    out = out.child(
        card(t)
            .gap_2()
            .child(
                text(tr(m::DestinationWorkspace_AssignedFileTypes))
                    .text_size(px(12.0))
                    .text_color(move || t.text_secondary()),
            )
            .child(assigned_row),
    );

    // Narrow-only Accepts checkboxes
    let mut accepts_row = view().flex_row().flex_wrap().gap_1();
    for ft in PremadeFileType::ALL {
        if instances::validate_accepts(&inst.uploader, &inst.settings, &[ft]).is_err() {
            continue;
        }
        let id_click = inst_id_acc.clone();
        accepts_row = accepts_row.child(choice_chip(
            t,
            premade_name(ft),
            move || {
                ui.selected_id.with(|sel| {
                    sel.as_deref().is_some_and(|cur| {
                        ui.table.with(|tb| {
                            tb.instance_by_id(cur)
                                .is_some_and(|i| i.accepts.contains(&ft))
                        })
                    })
                })
            },
            move || {
                let res = ui.update_routes(|tb| {
                    let Some(cur) = tb.instance_by_id(&id_click) else {
                        return Err(tr(m::DestinationRoutesWindow_InstanceGone).into());
                    };
                    let mut next = cur.accepts.clone();
                    if next.contains(&ft) {
                        next.retain(|p| *p != ft);
                    } else {
                        next.push(ft);
                    }
                    tb.set_instance_accepts(&id_click, next)
                });
                match res {
                    Ok(()) => {
                        ui.refresh_table();
                        ui.status.set((
                            StatusKind::Success,
                            fill(
                                m::DestinationRoutesWindow_UpdatedAccepts,
                                &[premade_name(ft)],
                            ),
                        ));
                    }
                    Err(e) => ui.status.set((StatusKind::Error, e)),
                }
            },
        ));
    }
    out = out.child(
        card(t)
            .gap_2()
            .child(
                text(tr(m::DestinationRoutesWindow_AcceptedFileTypes))
                    .text_size(px(12.0))
                    .text_color(move || t.text_secondary()),
            )
            .child(accepts_row),
    );

    // Per-instance OAuth card
    if instance_oauth::supports_instance_sign_in(&inst.uploader) {
        out = out.child(instance_oauth_card(t, ui, &inst));
    }

    // Settings editor (FTP / S3 / generic form / raw JSON)
    let uploader_switch = inst.uploader.clone();
    let toggle_bar = view()
        .flex_row()
        .items_center()
        .justify_between()
        .child(section_heading(t, tr(s::DestinationSettings_Settings)))
        .child(
            view()
                .flex_row()
                .gap_2()
                .child(action_button(
                    t,
                    move || {
                        if ui.json_view.get() {
                            tr(m::DestinationRoutesWindow_EditAsForm)
                        } else {
                            tr(m::DestinationRoutesWindow_EditAsJson)
                        }
                    },
                    ActionVariant::Secondary,
                    move || {
                        if ui.json_view.get_untracked() {
                            match parse_instance_settings_json(&ui.json_draft.get_untracked()) {
                                Ok(parsed) => {
                                    let next = FormEditorState::build(&parsed, &uploader_switch);
                                    ui.flat_obj.set(next.base.clone());
                                    ui.form_state.set(Some(next));
                                    ui.json_view.set(false);
                                }
                                Err(e) => ui.status.set((StatusKind::Error, e)),
                            }
                        } else if let Some(f) = ui.form_state.get_untracked() {
                            if f.has_unapplied_secret() {
                                ui.status.set((
                                    StatusKind::Error,
                                    tr(m::DestinationRoutesWindow_UnappliedCredential).into(),
                                ));
                                return;
                            }
                            match f.edited_settings() {
                                Ok(v) => {
                                    ui.json_draft.set(
                                        serde_json::to_string_pretty(&v)
                                            .unwrap_or_else(|_| "{}".into()),
                                    );
                                    ui.json_view.set(true);
                                }
                                Err(e) => ui.status.set((StatusKind::Error, e)),
                            }
                        } else {
                            ui.json_view.set(true);
                        }
                    },
                ))
                .child(action_button(
                    t,
                    tr(m::DestinationRoutesWindow_ApplySettings),
                    ActionVariant::Primary,
                    move || {
                        if ui.json_view.get_untracked() {
                            match parse_instance_settings_json(&ui.json_draft.get_untracked()) {
                                Ok(v) => {
                                    ui.commit_instance_settings(v);
                                }
                                Err(e) => ui.status.set((StatusKind::Error, e)),
                            }
                        } else if let Some(f) = ui.form_state.get_untracked() {
                            match f.edited_settings() {
                                Ok(v) => {
                                    ui.commit_instance_settings(v);
                                }
                                Err(e) => ui.status.set((StatusKind::Error, e)),
                            }
                        }
                    },
                )),
        );

    let inst_id_ftp = id.clone();
    let settings_block = when(
        move || ui.json_view.get(),
        move || {
            card(t)
                .gap_2()
                .child(hint_text(t, || {
                    tr(m::DestinationRoutesWindow_SettingsJsonLabel).to_owned()
                }))
                .child(
                    input()
                        .multiline(true)
                        .value(move || ui.json_draft.get())
                        .on_change(move |v: &str| ui.json_draft.set(v.to_owned()))
                        .w_full()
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

    let form_block = when(
        move || !ui.json_view.get(),
        move || {
            let is_ftp = ftp_view::is_ftp(&inst.uploader)
                && ui
                    .form_state
                    .with_untracked(|f| f.as_ref().is_some_and(|st| st.ftp.is_some()));
            let is_s3 = s3_view::is_s3(&inst.uploader)
                && ui
                    .form_state
                    .with_untracked(|f| f.as_ref().is_some_and(|st| st.s3_seeded.is_some()));
            if is_ftp {
                let id_t = inst_id_ftp.clone();
                let hook = FtpTestHook {
                    running: ui.ftp_running,
                    result: ui.ftp_result,
                    on_test: Arc::new(move || {
                        let Some(f) = ui.form_state.get_untracked() else {
                            return;
                        };
                        let Ok(edited) = f.edited_settings() else {
                            return;
                        };
                        let Some(stored) = ui
                            .store
                            .route_store
                            .with(|rs| rs.snapshot().instance_by_id(&id_t).cloned())
                        else {
                            return;
                        };
                        let base = ui.uploaders.get_untracked();
                        let Ok(req) = TestRequest::new(&stored, edited, base, known_hosts_path())
                        else {
                            ui.ftp_result.set(Some((
                                false,
                                tr(m::DestinationSettingsFtp_InvalidAccount).into(),
                            )));
                            return;
                        };
                        if let Err(e) = ftp_view::precheck(&req.account, &req.known_hosts) {
                            ui.ftp_result.set(Some((false, e)));
                            return;
                        }
                        ui.ftp_running.set(true);
                        ui.ftp_result.set(None);
                        let handle = blocking(move || {
                            let Some(sec) = secret_store() else {
                                return (false, "Secret store unavailable.".to_owned());
                            };
                            ftp_view::run_test(req, sec.as_ref(), Arc::new(AtomicBool::new(false)))
                        });
                        spawn(async move {
                            ui.ftp_running.set(false);
                            if let Ok(res) = handle.await {
                                ui.ftp_result.set(Some(res));
                            }
                        });
                    }),
                };
                ftp_view::ftp_account_cards(
                    t,
                    ui.flat_obj,
                    move |updated| sync_flat_into_form(ui, updated),
                    Some(hook),
                )
            } else if is_s3 {
                s3_view::s3_cards(t, ui.flat_obj, ui.s3_ep_choice, move |updated| {
                    sync_flat_into_form(ui, updated)
                })
            } else {
                let mut rows_card = card(t).gap_2();
                if let Some(st) = ui.form_state.get_untracked() {
                    if st.fields.is_empty() {
                        rows_card = rows_card.child(hint_text(t, || {
                            tr(m::DestinationRoutesWindow_NoSimpleSettings).to_owned()
                        }));
                    }
                    for (idx, field) in st.fields.into_iter().enumerate() {
                        rows_card = rows_card.child(render_form_row(t, ui.form_state, idx, field));
                    }
                    if !st.unsupported.is_empty() {
                        let list = st.unsupported.join(", ");
                        rows_card = rows_card.child(hint_text(t, move || {
                            fill(m::DestinationSettingsFtp_NotShown, &[&list])
                        }));
                    }
                }
                rows_card
            }
        },
    );

    out = out.child(
        view()
            .gap_2()
            .child(card(t).child(toggle_bar))
            .child(settings_block)
            .child(form_block),
    );

    if let Some(app_store) = store
        && is_remote_browsable
    {
        out = out.child(view().flex_row().child(action_button(
            t,
            tr(s::DestinationSettings_Remote_storage_browser),
            ActionVariant::Secondary,
            move || app_store.open_tool(crate::tools_views::ActiveTool::RemoteStorageBrowser),
        )));
    }

    // Remove card with compatible replacement
    let inst_id_ref_label = inst.id.clone();
    let inst_id_compat_label = inst_id_compat.clone();
    let mut rem_card = card(t)
        .gap_2()
        .child(section_heading(t, tr(m::DestinationRoutesWindow_Remove)));
    rem_card = rem_card
        .child(when(
            move || {
                ui.table.with(|tb| {
                    let referencing = tb.routes.iter().any(|r| r.instance_id == inst_id_ref_label)
                        || tb.file_type_overrides.iter().any(|o| {
                            o.target.strip_prefix("instance:") == Some(inst_id_ref_label.as_str())
                        });
                    referencing
                })
            },
            move || {
                let id_for_label = inst_id_compat_label.clone();
                hint_text(t, move || {
                    ui.table.with(|tb| {
                        if compatible_replacements(tb, &id_for_label).is_empty() {
                            tr(m::DestinationRoutesWindow_NoCompatibleReplacement).to_owned()
                        } else {
                            tr(m::DestinationRoutesWindow_ReplaceRoutesWith).to_owned()
                        }
                    })
                })
            },
        ))
        .child(each(
            move || {
                ui.table
                    .with(|tb| compatible_replacements(tb, &inst_id_compat))
            },
            |c| format!("{}:{}", c.id, c.name),
            move |item, _| {
                let c = item.get_untracked();
                let cid = c.id.clone();
                let cid_cmp = cid.clone();
                button()
                    .on_press(move || ui.replacement_id.set(Some(cid.clone())))
                    .px_2()
                    .py_1()
                    .rounded(px(4.0))
                    .bg(move || {
                        if ui.replacement_id.get().as_deref() == Some(cid_cmp.as_str()) {
                            t.control_bg_hover()
                        } else {
                            t.control_bg()
                        }
                    })
                    .border_1()
                    .border_color(move || t.control_border())
                    .child(
                        text(c.name)
                            .text_size(px(12.0))
                            .text_color(move || t.text()),
                    )
            },
        ))
        .child(action_button(
            t,
            tr(m::DestinationRoutesWindow_Remove),
            ActionVariant::Ghost,
            move || {
                let Some(sec) = secret_store() else { return };
                let rep = ui.replacement_id.get_untracked();
                match ui.update_routes(|tb| {
                    let name = tb
                        .instance_by_id(&inst_id_rem)
                        .map(|i| i.name.clone())
                        .unwrap_or_else(|| inst_id_rem.clone());
                    tb.remove_instance(&inst_id_rem, rep.as_deref(), Some(sec.as_ref()))?;
                    Ok(fill(m::DestinationRoutesWindow_RemovedInstance, &[&name]))
                }) {
                    Ok(msg) => {
                        let next_id = ui
                            .store
                            .route_store
                            .with(|rs| rs.snapshot().instances.first().map(|i| i.id.clone()));
                        ui.load_instance(next_id);
                        ui.status.set((StatusKind::Success, msg));
                    }
                    Err(e) => ui.status.set((StatusKind::Error, e)),
                }
            },
        ));

    out.child(rem_card)
}

fn instance_oauth_card(
    t: ShareXTheme,
    ui: RoutesUi,
    inst: &instances::DestinationInstance,
) -> View {
    let inst_for_oauth = inst.clone();
    let inst_id = inst.id.clone();
    let inst_id_status = inst_id.clone();
    let inst_id_wait = inst_id.clone();
    let inst_id_run = inst_id.clone();
    let inst_id_out = inst_id.clone();
    let inst_id_sub = inst_id.clone();
    let is_oauth1 = instance_oauth::is_oauth1_uploader(&inst.uploader);

    card(t)
        .gap_2()
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_2()
                .child(text(tr(m::DestinationRoutesWindow_Account)).text_size(px(13.0)).text_color(move || t.text()))
                .child(
                    text(move || {
                        if ui.sign_in.with(|s| {
                            s.as_ref().is_some_and(|(id, _)| id == &inst_id_status)
                        }) {
                            tr(m::DestinationRoutesWindow_WaitingForBrowser)
                        } else if ui.pending_code.with(|p| {
                            p.as_ref().is_some_and(|(id, _)| id == &inst_id_status)
                        }) {
                            tr(m::DestinationRoutesWindow_WaitingForCode)
                        } else if ui.account_signed_in.get() {
                            tr(m::DestinationRoutesWindow_SignedIn)
                        } else {
                            tr(m::DestinationRoutesWindow_NotSignedIn)
                        }
                    })
                    .text_size(px(12.0))
                    .text_color(move || {
                        if ui.account_signed_in.get() {
                            t.palette().task_continue_border.to_hsla()
                        } else {
                            t.text_secondary()
                        }
                    }),
                )
                .child(
                    view()
                        .flex_row()
                        .gap_2()
                        .child(action_button(
                            t,
                            move || {
                                if ui.account_signed_in.get() {
                                    tr(m::DestinationRoutesWindow_SignInAgain)
                                } else {
                                    tr(m::DestinationRoutesWindow_SignIn)
                                }
                            },
                            ActionVariant::Primary,
                            move || {
                                if ui.sign_in.with_untracked(Option::is_some) {
                                    return;
                                }
                                let Some(sec) = secret_store() else { return };
                                let uploaders = ui.uploaders.get_untracked();
                                let id_done = inst_for_oauth.id.clone();
                                let name = inst_for_oauth.name.clone();
                                if is_oauth1 {
                                    let legacy = instance_oauth::legacy_oauth1_consumer_for(&inst_for_oauth.uploader, &uploaders);
                                    let built = || sharex_uploaders::api_keys::oauth1_consumer(&inst_for_oauth.uploader).map(|(k, s)| (k.into(), s.into()));
                                    let consumer = match instance_oauth::resolve_oauth1_consumer(sec.as_ref(), &inst_for_oauth, legacy.or_else(built)) {
                                        Ok(c) => c,
                                        Err(e) => {
                                            ui.status.set((StatusKind::Error, e));
                                            return;
                                        }
                                    };
                                    let job = Job::default();
                                    let up = inst_for_oauth.uploader.clone();
                                    ui.sign_in.set(Some((id_done.clone(), job.cancel.clone())));
                                    ui.status.set((StatusKind::Info, fill(m::DestinationRoutesWindow_RequestingAuthorization, &[&name])));
                                    let h = blocking(move || instance_oauth::begin_oauth1(&job, &up, consumer).map(Box::new));
                                    spawn(async move {
                                        ui.sign_in.set(None);
                                        match h.await {
                                            Ok(Ok(p)) => {
                                                open_browser_url(&p.url);
                                                ui.pending_code.set(Some((id_done, PendingSignIn::OAuth1(p))));
                                                ui.code_draft.set(String::new());
                                                ui.status.set((StatusKind::Info, fill(m::DestinationRoutesWindow_ApproveInBrowser, &[&name])));
                                            }
                                            Ok(Err(e)) => ui.status.set((StatusKind::Error, e)),
                                            Err(e) => ui.status.set((StatusKind::Error, e.to_string())),
                                        }
                                    });
                                    return;
                                }
                                let legacy = instance_oauth::legacy_client_for(&inst_for_oauth.uploader, &uploaders);
                                let built = || sharex_uploaders::api_keys::oauth2_client(&inst_for_oauth.uploader).map(|(i, s)| (i.into(), s.into()));
                                let client = match instance_oauth::resolve_client(sec.as_ref(), &inst_for_oauth, legacy.or_else(built)) {
                                    Ok(c) => c,
                                    Err(e) => {
                                        ui.status.set((StatusKind::Error, e));
                                        return;
                                    }
                                };
                                let Some(cfg) = instance_oauth::oauth2_client_config_for(&inst_for_oauth.uploader) else { return };
                                if instance_oauth::sign_in_method_for(&inst_for_oauth) == instance_oauth::SignInMethod::PastedCode {
                                    match instance_oauth::begin_pasted_code(&inst_for_oauth.uploader, client, &cfg) {
                                        Ok(p) => {
                                            open_browser_url(&p.url);
                                            ui.pending_code.set(Some((id_done, PendingSignIn::OAuth2(Box::new(p)))));
                                            ui.code_draft.set(String::new());
                                            ui.status.set((StatusKind::Info, fill(m::DestinationRoutesWindow_ApproveInBrowser, &[&name])));
                                        }
                                        Err(e) => ui.status.set((StatusKind::Error, e)),
                                    }
                                } else {
                                    let job = Job::default();
                                    let up = inst_for_oauth.uploader.clone();
                                    ui.oauth_listener.begin(job.cancel.clone(), move || {
                                        ui.sign_in.set(None);
                                        ui.status.set((StatusKind::Info, tr(m::DestinationRoutesWindow_SignInCancelled).into()));
                                    });
                                    ui.sign_in.set(Some((id_done.clone(), job.cancel.clone())));
                                    ui.status.set((StatusKind::Info, fill(m::DestinationRoutesWindow_WaitingForBrowserSignIn, &[&name])));
                                    let h = blocking(move || instance_oauth::authorize_instance(&job, &up, client, &cfg, open_browser_url, SIGN_IN_TIMEOUT).map(CompletedSignIn::OAuth2));
                                    spawn(async move {
                                        ui.oauth_listener.finish();
                                        ui.sign_in.set(None);
                                        match h.await {
                                            Ok(Ok(signed_res)) => {
                                                let Some(sec2) = secret_store() else { return };
                                                let r = ui.update_routes(|tb| {
                                                    let Some(inst) = tb.instances.iter_mut().find(|i| i.id == id_done) else {
                                                        return Err(tr(m::DestinationRoutesWindow_RemovedWhileSigningIn).into());
                                                    };
                                                    match &signed_res {
                                                        CompletedSignIn::OAuth2(s) => instance_oauth::commit_sign_in(sec2.as_ref(), inst, s)?,
                                                        CompletedSignIn::OAuth1(s) => instance_oauth::commit_oauth1_sign_in(sec2.as_ref(), inst, s)?,
                                                    }
                                                    Ok(inst.name.clone())
                                                });
                                                match r {
                                                    Ok(nm) => {
                                                        ui.load_instance(Some(id_done));
                                                        let msg = if signed_res.who().is_empty() {
                                                            fill(m::DestinationRoutesWindow_SignedInInstance, &[&nm])
                                                        } else {
                                                            fill(m::DestinationRoutesWindow_SignedInInstanceAs, &[&nm, signed_res.who()])
                                                        };
                                                        ui.status.set((StatusKind::Success, msg));
                                                    }
                                                    Err(e) => ui.status.set((StatusKind::Error, e)),
                                                }
                                            }
                                            Ok(Err(e)) => {
                                                let low = e.to_ascii_lowercase();
                                                if low.contains("cancel") {
                                                    ui.status.set((StatusKind::Info, tr(m::DestinationRoutesWindow_SignInCancelled).into()));
                                                } else if low.contains("timed out") || low.contains("timeout") {
                                                    ui.status.set((StatusKind::Error, tr(m::DestinationRoutesWindow_SignInTimedOut).into()));
                                                } else {
                                                    ui.status.set((StatusKind::Error, e));
                                                }
                                            }
                                            Err(e) => ui.status.set((StatusKind::Error, e.to_string())),
                                        }
                                    });
                                }
                            },
                        ))
                        .child(when(
                            move || ui.sign_in.with(|s| s.as_ref().is_some_and(|(sid, _)| *sid == inst_id_run)),
                            move || {
                                action_button(t, tr(m::DestinationRoutesWindow_Cancel), ActionVariant::Ghost, move || {
                                    ui.sign_in.with_untracked(|s| {
                                        if let Some((_, c)) = s {
                                            c.store(true, Ordering::Relaxed);
                                        }
                                    });
                                    ui.sign_in.set(None);
                                    ui.oauth_listener.finish();
                                    ui.status.set((StatusKind::Info, tr(m::DestinationRoutesWindow_CancellingSignIn).into()));
                                })
                            },
                        ))
                        .child(when(
                            move || ui.account_signed_in.get(),
                            move || {
                                let id_o = inst_id_out.clone();
                                action_button(t, tr(m::DestinationRoutesWindow_SignOut), ActionVariant::Secondary, move || {
                                    let Some(sec) = secret_store() else { return };
                                    let r = ui.update_routes(|tb| {
                                        let Some(inst) = tb.instances.iter_mut().find(|i| i.id == id_o) else {
                                            return Err(tr(m::DestinationRoutesWindow_InstanceGone).into());
                                        };
                                        instance_oauth::sign_out_instance(sec.as_ref(), inst)?;
                                        Ok(fill(m::DestinationRoutesWindow_SignedOut, &[&inst.name]))
                                    });
                                    match r {
                                        Ok(msg) => {
                                            ui.load_instance(Some(id_o.clone()));
                                            ui.status.set((StatusKind::Success, msg));
                                        }
                                        Err(e) => ui.status.set((StatusKind::Error, e)),
                                    }
                                })
                            },
                        )),
                ),
        )
        .child(when(
            move || ui.pending_code.with(|p| p.as_ref().is_some_and(|(pid, _)| *pid == inst_id_wait)),
            move || {
                let id_s = inst_id_sub.clone();
                view()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(
                        text(tr(m::DestinationRoutesWindow_CodeLabel))
                            .text_size(px(12.0))
                            .text_color(move || t.text_secondary()),
                    )
                    .child(
                        input()
                            .placeholder(tr(m::DestinationRoutesWindow_CodeWatermark))
                            .value(move || ui.code_draft.get())
                            .on_change(move |v: &str| ui.code_draft.set(v.to_owned()))
                            .flex_1()
                            .h(px(32.0))
                            .px_2()
                            .rounded(px(4.0))
                            .bg(move || t.control_bg())
                            .border_1()
                            .border_color(move || t.control_border())
                            .text_color(move || t.text()),
                    )
                    .child(action_button(t, tr(m::DestinationRoutesWindow_SubmitCode), ActionVariant::Primary, move || {
                        let Some((pid, pending)) = ui.pending_code.get_untracked() else { return };
                        if pid != id_s {
                            return;
                        }
                        let code = ui.code_draft.get_untracked();
                        let job = Job::default();
                        ui.status.set((StatusKind::Info, tr(m::DestinationRoutesWindow_CheckingCodeWithProvider).into()));
                        let h = blocking(move || match pending {
                            PendingSignIn::OAuth2(p) => instance_oauth::complete_pasted_code(&job, &p, &code).map(CompletedSignIn::OAuth2),
                            PendingSignIn::OAuth1(p) => instance_oauth::complete_oauth1(&job, &p, &code).map(CompletedSignIn::OAuth1),
                        });
                        let id_done = id_s.clone();
                        spawn(async move {
                            match h.await {
                                Ok(Ok(signed_res)) => {
                                    if let Some(sec) = secret_store() {
                                        let _ = ui.update_routes(|tb| {
                                            let Some(inst) = tb.instances.iter_mut().find(|i| i.id == id_done) else {
                                                return Err(tr(m::DestinationRoutesWindow_RemovedWhileSigningIn).into());
                                            };
                                            match &signed_res {
                                                CompletedSignIn::OAuth2(s) => instance_oauth::commit_sign_in(sec.as_ref(), inst, s)?,
                                                CompletedSignIn::OAuth1(s) => instance_oauth::commit_oauth1_sign_in(sec.as_ref(), inst, s)?,
                                            }
                                            Ok(())
                                        });
                                    }
                                    ui.pending_code.set(None);
                                    ui.code_draft.set(String::new());
                                    ui.load_instance(Some(id_done));
                                    ui.status.set((StatusKind::Success, tr(m::DestinationRoutesWindow_SignedIn).into()));
                                }
                                Ok(Err(e)) => ui.status.set((StatusKind::Error, e)),
                                Err(e) => ui.status.set((StatusKind::Error, e.to_string())),
                            }
                        });
                    }))
                    .child(action_button(t, tr(m::DestinationRoutesWindow_Cancel), ActionVariant::Ghost, move || {
                        ui.pending_code.set(None);
                        ui.status.set((StatusKind::Info, tr(m::DestinationRoutesWindow_SignInCancelled).into()));
                    }))
            },
        ))
}

fn sync_flat_into_form(ui: RoutesUi, updated: &Value) {
    ui.form_state.update(|f| {
        if let Some(st) = f {
            for (idx, field) in st.fields.iter().enumerate() {
                if let Some(v) = updated.get(&field.key) {
                    let next = match field.kind {
                        FieldKind::Bool => RawInput::Bool(v.as_bool().unwrap_or(false)),
                        FieldKind::Integer => {
                            RawInput::Text(v.as_i64().map(|n| n.to_string()).unwrap_or_default())
                        }
                        FieldKind::Number => {
                            RawInput::Text(v.as_f64().map(|n| n.to_string()).unwrap_or_default())
                        }
                        _ => RawInput::Text(v.as_str().unwrap_or_default().to_owned()),
                    };
                    if let Some(slot) = st.raw.get_mut(idx) {
                        *slot = next;
                    }
                }
            }
        }
    });
}

pub(crate) fn file_types_tab_view(t: ShareXTheme, ui: RoutesUi) -> View {
    let add_route_card = card(t)
        .gap_2()
        .child(section_heading(t, tr(m::DestinationRoutesWindow_AddRoute)))
        .child(hint_text(t, || {
            fill(
                m::DestinationRoutesWindow_FileTypeRoutesHelp,
                &[premade_name(PremadeFileType::OtherFiles)],
            )
        }))
        .child(each(
            move || {
                ui.table.with(|tb| {
                    all_file_types(tb)
                        .into_iter()
                        .filter(|ft| !tb.routes.iter().any(|r| &r.file_type == ft))
                        .map(|ft| (ft.to_key(), file_type_name(tb, &ft)))
                        .collect::<Vec<_>>()
                })
            },
            |(k, _)| k.clone(),
            move |item, _| {
                let (key, label) = item.get_untracked();
                let k_click = key.clone();
                button()
                    .on_press(move || ui.add_route_ft.set(Some(k_click.clone())))
                    .px_2()
                    .py_1()
                    .rounded(px(4.0))
                    .bg(move || {
                        if ui.add_route_ft.get().as_deref() == Some(key.as_str()) {
                            t.control_bg_hover()
                        } else {
                            t.control_bg()
                        }
                    })
                    .border_1()
                    .border_color(move || t.control_border())
                    .child(text(label).text_size(px(12.0)).text_color(move || t.text()))
            },
        ))
        .child(when(
            move || {
                ui.table.with(|tb| {
                    all_file_types(tb)
                        .into_iter()
                        .all(|ft| tb.routes.iter().any(|r| r.file_type == ft))
                })
            },
            move || {
                hint_text(t, || {
                    tr(m::DestinationRoutesWindow_AllTypesRouted).to_owned()
                })
            },
        ))
        .child(each(
            move || {
                ui.table.with(|tb| {
                    let sel = ui
                        .add_route_ft
                        .get()
                        .and_then(|k| FileTypeRef::from_key(&k));
                    match sel {
                        Some(ft) => tb
                            .compatible_instances_for(&ft)
                            .into_iter()
                            .cloned()
                            .collect(),
                        None => tb.instances.clone(),
                    }
                })
            },
            |inst| format!("{}:{}", inst.id, inst.name),
            move |item, _| {
                let inst = item.get_untracked();
                let id = inst.id.clone();
                let id_cmp = id.clone();
                button()
                    .on_press(move || ui.add_route_inst.set(Some(id.clone())))
                    .px_2()
                    .py_1()
                    .rounded(px(4.0))
                    .bg(move || {
                        if ui.add_route_inst.get().as_deref() == Some(id_cmp.as_str()) {
                            t.control_bg_hover()
                        } else {
                            t.control_bg()
                        }
                    })
                    .border_1()
                    .border_color(move || t.control_border())
                    .child(
                        text(format!("{} [{}]", inst.name, inst.uploader))
                            .text_size(px(12.0))
                            .text_color(move || t.text()),
                    )
            },
        ))
        .child(when(
            move || {
                ui.table.with(|tb| {
                    let sel = ui
                        .add_route_ft
                        .get()
                        .and_then(|k| FileTypeRef::from_key(&k));
                    match sel {
                        Some(ft) => tb.compatible_instances_for(&ft).is_empty(),
                        None => tb.instances.is_empty(),
                    }
                })
            },
            move || {
                hint_text(t, || {
                    tr(m::DestinationRoutesWindow_NoCompatibleInstances).to_owned()
                })
            },
        ))
        .child(action_button(
            t,
            tr(m::DestinationRoutesWindow_AddRoute),
            ActionVariant::Primary,
            move || {
                let Some(ft_key) = ui.add_route_ft.get_untracked() else {
                    ui.status.set((
                        StatusKind::Error,
                        tr(m::DestinationRoutesWindow_SelectFileType).into(),
                    ));
                    return;
                };
                let Some(inst_id) = ui.add_route_inst.get_untracked() else {
                    ui.status.set((
                        StatusKind::Error,
                        fill(
                            m::DestinationRoutesWindow_SelectInstance,
                            &[tr(m::DestinationRoutesWindow_DestinationInstances)],
                        ),
                    ));
                    return;
                };
                let Some(ft) = FileTypeRef::from_key(&ft_key) else {
                    ui.status.set((
                        StatusKind::Error,
                        fill(m::DestinationRoutesWindow_UnknownFileType, &[&ft_key]),
                    ));
                    return;
                };
                match ui.update_routes(|tb| {
                    let name = file_type_name(tb, &ft);
                    tb.set_destination_route(ft, &inst_id)?;
                    Ok(fill(m::DestinationRoutesWindow_Routed, &[&name, &inst_id]))
                }) {
                    Ok(msg) => {
                        ui.add_route_ft.set(None);
                        ui.add_route_inst.set(None);
                        ui.refresh_table();
                        ui.status.set((StatusKind::Success, msg));
                    }
                    Err(e) => ui.status.set((StatusKind::Error, e)),
                }
            },
        ));

    let routes_list = card(t)
        .gap_2()
        .child(section_heading(
            t,
            tr(m::DestinationRoutesWindow_FileTypeRoutes),
        ))
        .child(each(
            move || {
                ui.table.with(|tb| {
                    tb.routes
                        .iter()
                        .map(|r| {
                            let ft_name = file_type_name(tb, &r.file_type);
                            let inst_name = tb
                                .instance_by_id(&r.instance_id)
                                .map(|i| i.name.clone())
                                .unwrap_or_else(|| {
                                    tr(m::DestinationRoutesWindow_MissingInstance).into()
                                });
                            (r.file_type.clone(), ft_name, inst_name)
                        })
                        .collect::<Vec<_>>()
                })
            },
            |(ft, _, _)| ft.to_key(),
            move |item, _| {
                let (ft, ft_name, inst_name) = item.get_untracked();
                let preview = match &ft {
                    FileTypeRef::Premade(pm) => premade_extension_preview(*pm),
                    FileTypeRef::Custom(_) => String::new(),
                };
                view()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        view()
                            .gap_1()
                            .child(
                                text(format!("{ft_name} -> {inst_name}"))
                                    .text_size(px(13.0))
                                    .text_color(move || t.text()),
                            )
                            .when(!preview.is_empty(), |v| {
                                v.child(
                                    text(preview)
                                        .text_size(px(11.0))
                                        .text_color(move || t.palette().text_secondary.to_hsla()),
                                )
                            }),
                    )
                    .child(action_button(
                        t,
                        tr(m::AccessibleName_Remove),
                        ActionVariant::Ghost,
                        move || {
                            let ft_rm = ft.clone();
                            let nm = ft_name.clone();
                            match ui.update_routes(|tb| {
                                let _ = tb.remove_destination_route(&ft_rm);
                                Ok(())
                            }) {
                                Ok(()) => {
                                    ui.refresh_table();
                                    ui.status.set((
                                        StatusKind::Success,
                                        fill(
                                            m::DestinationRoutesWindow_RemovedFileTypeRoute,
                                            &[&nm],
                                        ),
                                    ));
                                }
                                Err(e) => ui.status.set((StatusKind::Error, e)),
                            }
                        },
                    ))
            },
        ))
        .child(when(
            move || ui.table.with(|tb| tb.routes.is_empty()),
            move || {
                hint_text(t, || {
                    fill(
                        m::DestinationRoutesWindow_NoFileTypeRoutes,
                        &[
                            tr(m::DestinationRoutesWindow_DestinationInstances),
                            tr(m::DestinationRoutesWindow_Migration),
                        ],
                    )
                })
            },
        ));

    let custom_card = card(t)
        .gap_2()
        .child(section_heading(
            t,
            tr(m::DestinationRoutesWindow_CustomFileTypes),
        ))
        .child(hint_text(t, || {
            tr(m::DestinationRoutesWindow_CustomFileTypesHelp).to_owned()
        }))
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .gap_2()
                .child(
                    input()
                        .placeholder(tr(m::DestinationRoutesWindow_CustomNameWatermark))
                        .value(move || ui.custom_name.get())
                        .on_change(move |v: &str| ui.custom_name.set(v.to_owned()))
                        .w(px(180.0))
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
                        .placeholder(tr(m::DestinationRoutesWindow_CustomExtensionsWatermark))
                        .value(move || ui.custom_exts.get())
                        .on_change(move |v: &str| ui.custom_exts.set(v.to_owned()))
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
                    tr(m::DestinationRoutesWindow_AddCustomType),
                    ActionVariant::Primary,
                    move || {
                        let name = ui.custom_name.get_untracked();
                        let exts = match parse_extension_list(&ui.custom_exts.get_untracked()) {
                            Ok(v) => v,
                            Err(e) => {
                                ui.status.set((StatusKind::Error, e));
                                return;
                            }
                        };
                        match ui.update_routes(|tb| {
                            let refs: Vec<&str> = exts.iter().map(String::as_str).collect();
                            tb.add_custom_file_type(&name, &refs)
                        }) {
                            Ok(ct) => {
                                ui.custom_name.set(String::new());
                                ui.custom_exts.set(String::new());
                                ui.refresh_table();
                                ui.status.set((
                                    StatusKind::Success,
                                    fill(
                                        m::DestinationRoutesWindow_AddedCustomFileType,
                                        &[
                                            &ct.name,
                                            &ct.extensions
                                                .iter()
                                                .map(|e| format!(".{e}"))
                                                .collect::<Vec<_>>()
                                                .join(", "),
                                        ],
                                    ),
                                ));
                            }
                            Err(e) => ui.status.set((StatusKind::Error, e)),
                        }
                    },
                )),
        )
        .child(each(
            move || ui.table.with(|tb| tb.custom_file_types.clone()),
            |ct| format!("{}:{}", ct.id, ct.name),
            move |item, _| {
                let ct = item.get_untracked();
                let exts = ct
                    .extensions
                    .iter()
                    .map(|e| format!(".{e}"))
                    .collect::<Vec<_>>()
                    .join(", ");
                view()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        text(format!("{} ({exts})", ct.name))
                            .text_size(px(13.0))
                            .text_color(move || t.text()),
                    )
                    .child(action_button(
                        t,
                        tr(m::AccessibleName_Remove),
                        ActionVariant::Ghost,
                        move || {
                            let id = ct.id.clone();
                            let nm = ct.name.clone();
                            let _ = ui.update_routes(|tb| {
                                tb.routes
                                    .retain(|r| r.file_type != FileTypeRef::Custom(id.clone()));
                                tb.custom_file_types.retain(|c| c.id != id);
                                Ok(())
                            });
                            ui.refresh_table();
                            ui.status.set((
                                StatusKind::Success,
                                fill(m::DestinationRoutesWindow_RemovedCustomFileType, &[&nm]),
                            ));
                        },
                    ))
            },
        ));

    view()
        .gap_3()
        .child(add_route_card)
        .child(routes_list)
        .child(custom_card)
}

pub(crate) fn extensions_tab_view(t: ShareXTheme, store: AppStore, ui: RoutesUi) -> View {
    let target_open = signal(false);

    let editor_card = card(t)
        .gap_2()
        .child(section_heading(
            t,
            tr(m::DestinationRoutesWindow_AddExtensionRoute),
        ))
        .child(hint_text(t, || {
            tr(m::DestinationRoutesWindow_AddExtensionRouteHelp).to_owned()
        }))
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .gap_2()
                .child(
                    input()
                        .placeholder(tr(m::DestinationRoutesWindow_ExtensionsWatermark))
                        .value(move || ui.ext_input.get())
                        .on_change(move |v: &str| ui.ext_input.set(v.to_owned()))
                        .w(px(260.0))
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
                    move || {
                        let cur = ui.ext_target.get();
                        if cur.is_empty() {
                            tr(m::DestinationRoutesWindow_SelectTarget).to_owned()
                        } else {
                            ui.table.with(|tb| {
                                ui.uploaders.with(|up| {
                                    build_target_options(tb, up)
                                        .into_iter()
                                        .find(|o| o.key == cur)
                                        .map_or(cur, |o| o.label)
                                })
                            })
                        }
                    },
                    ActionVariant::Secondary,
                    move || target_open.set(!target_open.get_untracked()),
                ))
                .child(action_button(
                    t,
                    tr(m::DestinationRoutesWindow_SaveRoute),
                    ActionVariant::Primary,
                    move || {
                        let exts = match parse_extension_list(&ui.ext_input.get_untracked()) {
                            Ok(v) => v,
                            Err(e) => {
                                ui.status.set((StatusKind::Error, e));
                                return;
                            }
                        };
                        let key = ui.ext_target.get_untracked();
                        if key.trim().is_empty() {
                            ui.status.set((
                                StatusKind::Error,
                                tr(m::DestinationRoutesWindow_SelectTarget).into(),
                            ));
                            return;
                        }
                        let tb = ui.store.route_store.with(|rs| rs.snapshot());
                        let up = ui.uploaders.get_untracked();
                        let target = match RouteTarget::resolve_with_table(&key, &up, &tb) {
                            Ok(t) => t,
                            Err(e) => {
                                ui.status.set((StatusKind::Error, e.to_string()));
                                return;
                            }
                        };
                        for ext in &exts {
                            if let Err(e) = ui.update_routes(|table| {
                                table.set(ext, &target).map_err(|e| e.to_string())
                            }) {
                                ui.status.set((StatusKind::Error, e));
                                return;
                            }
                        }
                        ui.refresh_table();
                        ui.status.set((
                            StatusKind::Success,
                            fill(
                                m::DestinationRoutesWindow_Routed,
                                &[&exts.join(", "), &target.describe()],
                            ),
                        ));
                    },
                ))
                .child(action_button(
                    t,
                    tr(m::DestinationRoutesWindow_Clear),
                    ActionVariant::Ghost,
                    move || {
                        ui.ext_input.set(String::new());
                        ui.ext_target.set(String::new());
                    },
                )),
        )
        .child(when(
            move || target_open.get(),
            move || {
                let opts = ui
                    .table
                    .with(|tb| ui.uploaders.with(|up| build_target_options(tb, up)));
                let mut list = view()
                    .flex_row()
                    .flex_wrap()
                    .gap_1()
                    .p_2()
                    .rounded(px(4.0))
                    .bg(move || t.bg_main());
                for opt in opts {
                    let k = opt.key;
                    list = list.child(
                        button()
                            .on_press(move || {
                                ui.ext_target.set(k.clone());
                                target_open.set(false);
                            })
                            .px_2()
                            .py_1()
                            .rounded(px(4.0))
                            .bg(move || t.control_bg())
                            .border_1()
                            .border_color(move || t.control_border())
                            .child(
                                text(opt.label)
                                    .text_size(px(12.0))
                                    .text_color(move || t.text()),
                            ),
                    );
                }
                list
            },
        ));

    let list_card = card(t)
        .gap_2()
        .child(section_heading(
            t,
            tr(m::DestinationRoutesWindow_ActiveExtensionOverrides),
        ))
        .child(
            input()
                .placeholder(tr(m::DestinationRoutesWindow_FilterWatermark))
                .value(move || ui.ext_filter.get())
                .on_change(move |v: &str| ui.ext_filter.set(v.to_owned()))
                .w_full()
                .h(px(32.0))
                .px_2()
                .rounded(px(4.0))
                .bg(move || t.control_bg())
                .border_1()
                .border_color(move || t.control_border())
                .text_color(move || t.text()),
        )
        .child(each(
            move || {
                let q = ui.ext_filter.get().trim().to_ascii_lowercase();
                ui.table.with(|tb| {
                    ui.uploaders.with(|up| {
                        tb.file_type_overrides
                            .iter()
                            .filter(|r| {
                                q.is_empty()
                                    || r.extension.to_ascii_lowercase().contains(&q)
                                    || r.target.to_ascii_lowercase().contains(&q)
                            })
                            .map(|r| {
                                let label = RouteTarget::resolve_with_table(&r.target, up, tb)
                                    .map(|tgt| tgt.describe())
                                    .unwrap_or_else(|_| {
                                        fill(m::DestinationRoutesWindow_MissingTarget, &[&r.target])
                                    });
                                (r.extension.clone(), r.target.clone(), label)
                            })
                            .collect::<Vec<_>>()
                    })
                })
            },
            |(ext, tgt, _)| format!("{ext}:{tgt}"),
            move |item, _| {
                let (ext, tgt, label) = item.get_untracked();
                let ext_edit = ext.clone();
                let ext_rem = ext.clone();
                view()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        text(format!(".{ext} -> {label}"))
                            .text_size(px(13.0))
                            .text_color(move || t.text()),
                    )
                    .child(
                        view()
                            .flex_row()
                            .gap_2()
                            .child(action_button(
                                t,
                                tr(m::DestinationRoutesWindow_Edit),
                                ActionVariant::Secondary,
                                move || {
                                    ui.ext_input.set(ext_edit.clone());
                                    ui.ext_target.set(tgt.clone());
                                    ui.status.set((
                                        StatusKind::Info,
                                        fill(
                                            m::DestinationRoutesWindow_LoadedExtension,
                                            &[&ext_edit],
                                        ),
                                    ));
                                },
                            ))
                            .child(action_button(
                                t,
                                tr(m::AccessibleName_Remove),
                                ActionVariant::Ghost,
                                move || match ui.update_routes(|table| Ok(table.remove(&ext_rem))) {
                                    Ok(true) => {
                                        ui.refresh_table();
                                        ui.status.set((
                                            StatusKind::Success,
                                            fill(
                                                m::DestinationRoutesWindow_RemovedExtensionRoute,
                                                &[&ext_rem],
                                            ),
                                        ));
                                    }
                                    Ok(false) => {
                                        ui.status.set((
                                            StatusKind::Info,
                                            fill(
                                                m::DestinationRoutesWindow_NoExtensionRoute,
                                                &[&ext_rem],
                                            ),
                                        ));
                                    }
                                    Err(e) => ui.status.set((StatusKind::Error, e)),
                                },
                            )),
                    )
            },
        ))
        .child(when(
            move || ui.table.with(|tb| tb.file_type_overrides.is_empty()),
            move || {
                hint_text(t, || {
                    tr(m::DestinationRoutesWindow_NoExtensionOverrides).to_owned()
                })
            },
        ))
        .child(when(
            move || {
                let q = ui.ext_filter.get().trim().to_ascii_lowercase();
                !q.is_empty()
                    && ui.table.with(|tb| {
                        !tb.file_type_overrides.is_empty()
                            && !tb.file_type_overrides.iter().any(|r| {
                                r.extension.to_ascii_lowercase().contains(&q)
                                    || r.target.to_ascii_lowercase().contains(&q)
                            })
                    })
            },
            move || {
                hint_text(t, || {
                    tr(m::DestinationRoutesWindow_NoExtensionOverridesMatch).to_owned()
                })
            },
        ));

    let test_card = card(t)
        .gap_2()
        .child(section_heading(
            t,
            tr(m::DestinationRoutesWindow_TestFileRouting),
        ))
        .child(
            input()
                .placeholder(tr(m::DestinationRoutesWindow_FileNameWatermark))
                .value(move || ui.test_file.get())
                .on_change(move |v: &str| ui.test_file.set(v.to_owned()))
                .w_full()
                .h(px(32.0))
                .px_2()
                .rounded(px(4.0))
                .bg(move || t.control_bg())
                .border_1()
                .border_color(move || t.control_border())
                .text_color(move || t.text()),
        )
        .child(hint_text(t, move || {
            let name = ui.test_file.get();
            ui.table.with(|tb| {
                ui.uploaders.with(|up| {
                    let dests = Destinations {
                        image: store.image_dest.get(),
                        image_file: store.file_dest.get(),
                        text: store.text_dest.get(),
                        text_file: store.file_dest.get(),
                        file: store.file_dest.get(),
                        url_shortener: store.shortener_dest.get(),
                    };
                    let (ok, head, detail) = explain_filename_summary(&name, tb, up, &dests);
                    let prefix = if ok { "" } else { "! " };
                    if detail.is_empty() {
                        format!("{prefix}{head}")
                    } else {
                        format!("{prefix}{head} ({detail})")
                    }
                })
            })
        }));

    view()
        .gap_3()
        .child(editor_card)
        .child(list_card)
        .child(test_card)
}

pub(crate) fn migration_tab_view(
    t: ShareXTheme,
    store: AppStore,
    tab: Signal<usize>,
    ui: RoutesUi,
) -> View {
    card(t)
        .gap_2()
        .child(section_heading(
            t,
            tr(m::DestinationRoutesWindow_MigrateTitle),
        ))
        .child(hint_text(t, || {
            tr(m::DestinationRoutesWindow_MigrationHelp).to_owned()
        }))
        .child(
            view()
                .flex_row()
                .gap_2()
                .child(action_button(
                    t,
                    tr(m::DestinationRoutesWindow_PreviewMigration),
                    ActionVariant::Secondary,
                    move || {
                        let cfg = load_app_config();
                        let hk_cfg = sharex_core::settings::HotkeysConfig {
                            hotkeys: store.hotkeys.get_untracked(),
                            ..Default::default()
                        };
                        let up = ui.uploaders.get_untracked();
                        let res = migrate_from_legacy(&cfg, &hk_cfg, &up);
                        ui.status.set((
                            StatusKind::Info,
                            fill(
                                m::DestinationRoutesWindow_MigrationPreview,
                                &[
                                    &res.report.created_instances.len().to_string(),
                                    &res.report.created_routes.len().to_string(),
                                    &res.report.hotkey_overrides.len().to_string(),
                                    &res.report.unmapped.len().to_string(),
                                ],
                            ),
                        ));
                        ui.migration_preview.set(Some(res.report));
                    },
                ))
                .child(action_button(
                    t,
                    tr(m::DestinationRoutesWindow_ApplyMigration),
                    ActionVariant::Primary,
                    move || {
                        let unmigrated = ui
                            .store
                            .route_store
                            .with(|rs| instances::check_table_is_unmigrated(&rs.snapshot()));
                        if let Err(e) = unmigrated {
                            let cfg = load_app_config();
                            let mut hk_cfg = sharex_core::settings::HotkeysConfig {
                                hotkeys: store.hotkeys.get_untracked(),
                                ..Default::default()
                            };
                            let up = ui.uploaders.get_untracked();
                            let preview = migrate_from_legacy(&cfg, &hk_cfg, &up);
                            let snap = ui.store.route_store.with(|rs| rs.snapshot());
                            let missing =
                                instances::repair_hotkey_overrides(&mut hk_cfg, &preview, &snap)
                                    .changed;
                            let mut msg = e.to_string();
                            if missing > 0 {
                                msg.push(' ');
                                msg.push_str(&fill(
                                    m::DestinationRoutesWindow_MissingHotkeyOverrides,
                                    &[&missing.to_string()],
                                ));
                            }
                            ui.status.set((StatusKind::Error, msg));
                            return;
                        }
                        if headless() {
                            ui.status.set((
                                StatusKind::Error,
                                tr(m::DestinationRoutesWindow_SandboxNoMigration).into(),
                            ));
                            return;
                        }
                        let Some(sec) = secret_store() else { return };
                        let cfg = load_app_config();
                        let mut hk_cfg = sharex_core::settings::HotkeysConfig {
                            hotkeys: store.hotkeys.get_untracked(),
                            ..Default::default()
                        };
                        let up = ui.uploaders.get_untracked();
                        let migrated = instances::migrate_from_legacy_with_secrets(
                            &cfg,
                            &hk_cfg,
                            &up,
                            Some(sec.as_ref()),
                        );
                        let report = migrated.report.clone();
                        let hk_path = config_dir()
                            .map(|d| d.join("HotkeysConfig.json"))
                            .unwrap_or_default();
                        let res = ui.store.route_store.with(|rs| {
                            instances::apply_migration(
                                rs,
                                false,
                                &hk_path,
                                None,
                                &mut hk_cfg,
                                &migrated,
                                sec.as_ref(),
                            )
                        });
                        match res {
                            Ok(changed) => {
                                store.bump_routes();
                                store.hotkeys.set(hk_cfg.hotkeys);
                                ui.migration_preview.set(Some(report.clone()));
                                let first_id = ui.store.route_store.with(|rs| {
                                    rs.snapshot().instances.first().map(|i| i.id.clone())
                                });
                                ui.load_instance(first_id);
                                tab.set(TAB_INSTANCES);
                                ui.status.set((
                                    StatusKind::Success,
                                    fill(
                                        m::DestinationRoutesWindow_MigrationApplied,
                                        &[
                                            &report.created_instances.len().to_string(),
                                            &report.created_routes.len().to_string(),
                                            &changed.to_string(),
                                        ],
                                    ),
                                ));
                            }
                            Err(e) => ui.status.set((
                                StatusKind::Error,
                                fill(
                                    m::DestinationRoutesWindow_MigrationNotApplied,
                                    &[&e.to_string()],
                                ),
                            )),
                        }
                    },
                )),
        )
        .child(when(
            move || ui.migration_preview.with(Option::is_some),
            move || {
                hint_text(t, move || {
                    ui.migration_preview.with(|r| match r {
                        Some(rep) => {
                            let mut summary = fill(
                                m::DestinationRoutesWindow_MigrationSummary,
                                &[
                                    &rep.created_instances.len().to_string(),
                                    &rep.created_routes.len().to_string(),
                                    &rep.hotkey_overrides.len().to_string(),
                                    &rep.unmapped.len().to_string(),
                                ],
                            );
                            if !rep.created_routes.is_empty() {
                                summary.push('\n');
                                summary.push_str(&fill(
                                    m::DestinationRoutesWindow_MigrationRoutes,
                                    &[&rep.created_routes.join("  •  ")],
                                ));
                            }
                            if !rep.unmapped.is_empty() {
                                summary.push('\n');
                                summary.push_str(&fill(
                                    m::DestinationRoutesWindow_MigrationUnmapped,
                                    &[&rep.unmapped.join("; ")],
                                ));
                            }
                            summary
                        }
                        None => String::new(),
                    })
                })
            },
        ))
}

fn render_form_row(
    t: ShareXTheme,
    form: LocalSlot<Option<FormEditorState>>,
    idx: usize,
    field: FormField,
) -> View {
    let label = field.label.clone();
    match field.kind {
        FieldKind::Bool => view().child(setting_toggle_row(
            t,
            label,
            move || {
                form.with(|f| {
                    f.as_ref()
                        .and_then(|s| s.raw.get(idx))
                        .is_some_and(|r| matches!(r, RawInput::Bool(true)))
                })
            },
            move |v| {
                form.update(|f| {
                    if let Some(st) = f
                        && let Some(slot) = st.raw.get_mut(idx)
                    {
                        *slot = RawInput::Bool(v);
                    }
                });
            },
        )),
        FieldKind::Secret => view()
            .flex_row()
            .items_center()
            .justify_between()
            .gap_3()
            .child(
                view()
                    .w(px(210.0))
                    .flex_shrink_0()
                    .child(text(label).text_size(px(13.0)).text_color(move || t.text())),
            )
            .child(
                input()
                    .masked(true)
                    .value(move || {
                        form.with(|f| match f.as_ref().and_then(|s| s.raw.get(idx)) {
                            Some(RawInput::Text(s)) => s.clone(),
                            _ => String::new(),
                        })
                    })
                    .on_change(move |v: &str| {
                        let next = v.to_owned();
                        form.update(|f| {
                            if let Some(st) = f
                                && let Some(slot) = st.raw.get_mut(idx)
                            {
                                *slot = RawInput::Text(next);
                            }
                        });
                    })
                    .w(px(300.0))
                    .h(px(32.0))
                    .px_2()
                    .rounded(px(4.0))
                    .bg(move || t.control_bg())
                    .border_1()
                    .border_color(move || t.control_border())
                    .text_color(move || t.text()),
            ),
        FieldKind::StringList => view()
            .gap_1()
            .child(text(label).text_size(px(13.0)).text_color(move || t.text()))
            .child(
                input()
                    .multiline(true)
                    .value(move || {
                        form.with(|f| match f.as_ref().and_then(|s| s.raw.get(idx)) {
                            Some(RawInput::Text(s)) => s.clone(),
                            _ => String::new(),
                        })
                    })
                    .on_change(move |v: &str| {
                        let next = v.to_owned();
                        form.update(|f| {
                            if let Some(st) = f
                                && let Some(slot) = st.raw.get_mut(idx)
                            {
                                *slot = RawInput::Text(next);
                            }
                        });
                    })
                    .w_full()
                    .h(px(90.0))
                    .p_2()
                    .rounded(px(4.0))
                    .bg(move || t.control_bg())
                    .border_1()
                    .border_color(move || t.control_border())
                    .text_color(move || t.text()),
            ),
        FieldKind::Choice(choices) => {
            let mut chips = view().flex_row().flex_wrap().gap_1().justify_end();
            for ((val, _), text_lbl) in choices.values.iter().zip(choices.labels()) {
                let raw_val = *val;
                chips = chips.child(choice_chip(
                    t,
                    text_lbl,
                    move || {
                        form.with(|f| match f.as_ref().and_then(|s| s.raw.get(idx)) {
                            Some(RawInput::Text(cur)) => cur.eq_ignore_ascii_case(raw_val),
                            _ => false,
                        })
                    },
                    move || {
                        form.update(|f| {
                            if let Some(st) = f
                                && let Some(slot) = st.raw.get_mut(idx)
                            {
                                *slot = RawInput::Text(raw_val.to_owned());
                            }
                        });
                    },
                ));
            }
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_3()
                .child(
                    view()
                        .w(px(210.0))
                        .flex_shrink_0()
                        .child(text(label).text_size(px(13.0)).text_color(move || t.text())),
                )
                .child(chips)
        }
        FieldKind::Text | FieldKind::Integer | FieldKind::Number => {
            let w = if matches!(field.kind, FieldKind::Integer | FieldKind::Number) {
                140.0
            } else {
                300.0
            };
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_3()
                .child(
                    view()
                        .w(px(210.0))
                        .flex_shrink_0()
                        .child(text(label).text_size(px(13.0)).text_color(move || t.text())),
                )
                .child(text_box(
                    t,
                    Some(w),
                    move || {
                        form.with(|f| match f.as_ref().and_then(|s| s.raw.get(idx)) {
                            Some(RawInput::Text(s)) => s.clone(),
                            _ => String::new(),
                        })
                    },
                    move |v| {
                        form.update(|f| {
                            if let Some(st) = f
                                && let Some(slot) = st.raw.get_mut(idx)
                            {
                                *slot = RawInput::Text(v);
                            }
                        });
                    },
                ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn make_instance(id: &str, name: &str) -> instances::DestinationInstance {
        instances::DestinationInstance {
            id: id.to_owned(),
            name: name.to_owned(),
            uploader: "AmazonS3".to_owned(),
            accepts: vec![],
            settings: json!({}),
            secret_ref: None,
        }
    }

    #[test]
    fn reconcile_selected_instance_preserves_existing_and_falls_back_when_removed() {
        let mut tb = FileTypeRouteTable::default();
        assert_eq!(reconcile_selected_instance(&tb, None), None);
        assert_eq!(reconcile_selected_instance(&tb, Some("missing")), None);

        tb.instances.push(make_instance("a", "S3 Images"));
        tb.instances.push(make_instance("b", "S3 Text"));

        assert_eq!(
            reconcile_selected_instance(&tb, Some("b")).as_deref(),
            Some("b")
        );
        assert_eq!(reconcile_selected_instance(&tb, None).as_deref(), Some("a"));
        assert_eq!(
            reconcile_selected_instance(&tb, Some("deleted")).as_deref(),
            Some("a")
        );
    }
}
