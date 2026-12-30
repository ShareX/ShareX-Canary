//! Application settings Export/Import/Reset card (`app_settings/backup.rs` + `settings_transfer.rs`) (#2009).

#[allow(unused_imports)]
use crate::file_dialog_compat::{OpenDialog, SaveDialog, pick_paths, pick_save_path};
use std::path::{Path, PathBuf};

use nsh_core::{file_dialog::FileFilter, prelude::*};
use sharex_core::settings::{
    self, ApplicationConfig, HotkeysConfig, SHAREX_VERSION,
    transfer::{
        self, APPLICATION_CONFIG_NAME, ARCHIVE_EXTENSION, FILE_TYPE_ROUTES_NAME, HISTORY_NAME,
        HOTKEYS_CONFIG_NAME, ImportPackage, TransferError, UPLOADERS_CONFIG_NAME,
    },
};
use sharex_l10n::{main as m, tr};
use sharex_nsh_ui::{
    ActionVariant, ShareXTheme, action_button, card, section_heading, setting_toggle_row,
};
use sharex_uploaders::{
    FileTypeRouteTable, UploadersConfig,
    instance_secrets::instance_secret_key,
    oauth::secrets::{PlatformSecretStore, SecretStore},
};

use crate::{
    capture_service,
    settings_task::hint_text,
    store::AppStore,
    store_settings::{config_dir, headless, load_app_config},
};

#[derive(Debug, Default)]
pub(crate) struct Outcome {
    pub backup: Option<PathBuf>,
    pub needs_credentials: Vec<String>,
    pub history_skipped: bool,
    pub default_account_instances: Vec<String>,
}

pub(crate) struct PreparedImport {
    pub package: ImportPackage,
    pub application: Option<(ApplicationConfig, String)>,
    pub hotkeys: Option<(HotkeysConfig, String)>,
    pub uploaders: Option<(UploadersConfig, String)>,
    pub routes: Option<FileTypeRouteTable>,
}

fn read_settings<T>(
    name: &str,
    text: &str,
    parse: &mut dyn FnMut(serde_json::Value) -> anyhow::Result<T>,
) -> Result<T, TransferError> {
    let value: serde_json::Value =
        serde_json::from_str(transfer::strip_bom(text)).map_err(|e| {
            TransferError::InvalidSettings {
                name: name.to_owned(),
                reason: e.to_string(),
            }
        })?;
    settings::parse_value(value, parse).map_err(|e| TransferError::InvalidSettings {
        name: name.to_owned(),
        reason: format!("{e:#}"),
    })
}

pub(crate) fn pin_secret_refs(table: &mut FileTypeRouteTable) -> usize {
    let mut changed = 0;
    for instance in &mut table.instances {
        let own = instance_secret_key(&instance.uploader, &instance.id);
        if instance.secret_ref.as_deref().is_some_and(|r| r != own) {
            instance.secret_ref = Some(own);
            changed += 1;
        }
    }
    changed
}

pub(crate) fn prepare_import(path: &Path) -> Result<PreparedImport, TransferError> {
    let package = transfer::read_package_from_path(path)?;
    let application = match &package.application {
        Some(t) => Some((
            read_settings(APPLICATION_CONFIG_NAME, t, &mut |v| {
                Ok(serde_json::from_value(v)?)
            })?,
            t.clone(),
        )),
        None => None,
    };
    let hotkeys = match &package.hotkeys {
        Some(t) => Some((
            read_settings(HOTKEYS_CONFIG_NAME, t, &mut |v| {
                Ok(serde_json::from_value(v)?)
            })?,
            t.clone(),
        )),
        None => None,
    };
    let uploaders = match &package.uploaders {
        Some(t) => Some((
            read_settings(UPLOADERS_CONFIG_NAME, t, &mut |v| {
                Ok(UploadersConfig::from_legacy_value(v)?)
            })?,
            t.clone(),
        )),
        None => None,
    };
    let routes = match &package.routes {
        Some(t) => {
            let mut table: FileTypeRouteTable = serde_json::from_str(transfer::strip_bom(t))
                .map_err(|e| TransferError::InvalidSettings {
                    name: FILE_TYPE_ROUTES_NAME.to_owned(),
                    reason: e.to_string(),
                })?;
            pin_secret_refs(&mut table);
            Some(table)
        }
        None => None,
    };
    Ok(PreparedImport {
        package,
        application,
        hotkeys,
        uploaders,
        routes,
    })
}

fn dir_paths(dir: &Path) -> sharex_core::paths::AppPaths {
    sharex_core::paths::AppPaths {
        personal_folder: dir.to_path_buf(),
        portable: false,
        sandbox: false,
    }
}

fn current_files(paths: &sharex_core::paths::AppPaths, cfg: &ApplicationConfig) -> [PathBuf; 4] {
    let hotkeys = cfg.custom_hotkeys_config_path.as_deref().unwrap_or("");
    let uploaders = cfg.custom_uploaders_config_path.as_deref().unwrap_or("");
    [
        paths.application_config_file(),
        paths.hotkeys_config_file(hotkeys),
        paths.uploaders_config_file_for(cfg),
        paths.file_type_routes_file(uploaders),
    ]
}

fn keep_local_folders(
    config: &mut ApplicationConfig,
    text: &str,
    current: &ApplicationConfig,
) -> Result<String, TransferError> {
    if config.custom_hotkeys_config_path == current.custom_hotkeys_config_path
        && config.custom_uploaders_config_path == current.custom_uploaders_config_path
        && config.browser_path == current.browser_path
    {
        return Ok(text.to_owned());
    }
    config.custom_hotkeys_config_path = current.custom_hotkeys_config_path.clone();
    config.custom_uploaders_config_path = current.custom_uploaders_config_path.clone();
    config.browser_path = current.browser_path.clone();
    let mut value: serde_json::Value =
        serde_json::from_str(transfer::strip_bom(text)).map_err(|e| {
            TransferError::InvalidSettings {
                name: APPLICATION_CONFIG_NAME.to_owned(),
                reason: e.to_string(),
            }
        })?;
    if let Some(map) = value.as_object_mut() {
        let opt = |p: &Option<String>| {
            p.clone()
                .map_or(serde_json::Value::Null, serde_json::Value::String)
        };
        map.insert(
            "CustomHotkeysConfigPath".into(),
            opt(&current.custom_hotkeys_config_path),
        );
        map.insert(
            "CustomUploadersConfigPath".into(),
            opt(&current.custom_uploaders_config_path),
        );
        map.insert("BrowserPath".into(), opt(&current.browser_path));
    }
    serde_json::to_string_pretty(&value).map_err(|e| TransferError::InvalidSettings {
        name: APPLICATION_CONFIG_NAME.to_owned(),
        reason: e.to_string(),
    })
}

pub(crate) fn export_entries_from_dir(
    dir: &Path,
    hotkeys_list: &[sharex_core::settings::HotkeySettings],
) -> std::io::Result<Vec<(String, Vec<u8>)>> {
    let json = |e: serde_json::Error| std::io::Error::other(e.to_string());
    let paths = dir_paths(dir);
    let mut config: ApplicationConfig = settings::load(&paths.application_config_file(), None);
    config.application_version = SHAREX_VERSION.into();
    let mut uploaders: UploadersConfig =
        settings::load(&paths.uploaders_config_file_for(&config), None);
    uploaders.application_version = SHAREX_VERSION.into();
    let mut hotkeys: HotkeysConfig = settings::load(
        &paths.hotkeys_config_file(config.custom_hotkeys_config_path.as_deref().unwrap_or("")),
        None,
    );
    if !hotkeys_list.is_empty() {
        hotkeys.hotkeys = hotkeys_list.to_vec();
    }
    hotkeys.application_version = SHAREX_VERSION.into();
    for h in &mut hotkeys.hotkeys {
        h.task_settings.cleanup();
    }
    let routes: FileTypeRouteTable = settings::load(
        &paths.file_type_routes_file(config.custom_uploaders_config_path.as_deref().unwrap_or("")),
        None,
    );
    Ok(vec![
        (
            APPLICATION_CONFIG_NAME.into(),
            serde_json::to_vec_pretty(&config).map_err(json)?,
        ),
        (
            UPLOADERS_CONFIG_NAME.into(),
            serde_json::to_vec_pretty(&uploaders).map_err(json)?,
        ),
        (
            HOTKEYS_CONFIG_NAME.into(),
            serde_json::to_vec_pretty(&hotkeys).map_err(json)?,
        ),
        (
            FILE_TYPE_ROUTES_NAME.into(),
            serde_json::to_vec_pretty(&routes).map_err(json)?,
        ),
    ])
}

pub(crate) fn export_archive_to(
    path: &Path,
    mut entries: Vec<(String, Vec<u8>)>,
    history_db: Option<&Path>,
) -> Result<(), TransferError> {
    if let Some(db) = history_db.filter(|d| d.is_file()) {
        let mut temp_name = path.as_os_str().to_owned();
        temp_name.push(format!(".{}.history", std::process::id()));
        let copy = PathBuf::from(temp_name);
        let bytes = sharex_history::snapshot(db, &copy)
            .map_err(|e| {
                TransferError::Io(std::io::Error::other(format!(
                    "the history cannot be copied: {e}"
                )))
            })
            .and_then(|()| Ok(std::fs::read(&copy)?));
        let _ = std::fs::remove_file(&copy);
        entries.push((HISTORY_NAME.into(), bytes?));
    }
    let borrowed: Vec<(&str, &[u8])> = entries
        .iter()
        .map(|(n, d)| (n.as_str(), d.as_slice()))
        .collect();
    transfer::write_archive(path, &borrowed)
}

pub(crate) fn apply_import_in(
    dir: &Path,
    prepared: PreparedImport,
    secrets: &dyn SecretStore,
) -> Result<(Outcome, ApplicationConfig, HotkeysConfig), TransferError> {
    let paths = dir_paths(dir);
    let current_cfg: ApplicationConfig = settings::load(&paths.application_config_file(), None);
    let current_hk: HotkeysConfig = settings::load(
        &paths.hotkeys_config_file(
            current_cfg
                .custom_hotkeys_config_path
                .as_deref()
                .unwrap_or(""),
        ),
        None,
    );
    let mut outcome = Outcome {
        history_skipped: prepared.package.has_history,
        ..Outcome::default()
    };

    let application = match prepared.application {
        Some((mut cfg, text)) => {
            let text = keep_local_folders(&mut cfg, &text, &current_cfg)?;
            Some((cfg, text))
        }
        None => None,
    };

    let mut targets = current_files(&paths, &current_cfg);
    if let Some((cfg, _)) = &application {
        targets[2] = paths.uploaders_config_file_for(cfg);
    }
    let [app_file, hk_file, up_file, routes_file] = targets.clone();
    let refs: Vec<&Path> = targets.iter().map(PathBuf::as_path).collect();
    outcome.backup = transfer::backup_files(&paths.backup_folder(), "Before-import", &refs)?;

    let mut files = Vec::new();
    if let Some((_, text)) = &application {
        files.push((app_file, text.clone()));
    }
    if let Some((_, text)) = &prepared.hotkeys {
        files.push((hk_file, text.clone()));
    }
    if let Some((_, text)) = &prepared.uploaders {
        files.push((up_file, text.clone()));
    }
    if let Some(mut table) = prepared.routes {
        if table
            .instances
            .iter()
            .any(|i| sharex_uploaders::instances::has_inline_secrets(&i.settings))
        {
            table
                .seal_inline_secrets(secrets)
                .map_err(|e| TransferError::Io(std::io::Error::other(e)))?;
        }
        outcome.needs_credentials = table
            .instances
            .iter()
            .filter(|i| {
                i.secret_ref
                    .as_deref()
                    .is_some_and(|key| matches!(secrets.get(key), Ok(None)))
            })
            .map(|i| i.name.clone())
            .collect();
        let routes_json =
            serde_json::to_string_pretty(&table).map_err(|e| TransferError::InvalidSettings {
                name: FILE_TYPE_ROUTES_NAME.to_owned(),
                reason: e.to_string(),
            })?;
        files.push((routes_file, routes_json));
    }

    let staged = transfer::stage_files(&files)?;
    if let Err(failure) = transfer::commit_staged(&staged) {
        let _ = transfer::restore_files(outcome.backup.as_deref(), &failure.committed);
        return Err(TransferError::Io(std::io::Error::other(
            failure.error.to_string(),
        )));
    }

    let upload_disabled = sharex_core::sys::disable_upload_policy();
    let mut final_cfg = application.map(|(c, _)| c).unwrap_or(current_cfg);
    sharex_core::settings::compat::application_config(&mut final_cfg, upload_disabled);
    let mut final_hk = prepared.hotkeys.map(|(h, _)| h).unwrap_or(current_hk);
    sharex_core::settings::compat::hotkeys_config(
        &mut final_hk,
        &final_cfg.application_version,
        upload_disabled,
    );
    Ok((outcome, final_cfg, final_hk))
}

pub(crate) fn reset_in(
    dir: &Path,
) -> Result<(Outcome, ApplicationConfig, HotkeysConfig), TransferError> {
    let paths = dir_paths(dir);
    let current_cfg: ApplicationConfig = settings::load(&paths.application_config_file(), None);
    let [app_file, hk_file, _, routes_file] = current_files(&paths, &current_cfg);
    let mut cfg = ApplicationConfig::default();
    cfg.custom_hotkeys_config_path = current_cfg.custom_hotkeys_config_path.clone();
    cfg.custom_uploaders_config_path = current_cfg.custom_uploaders_config_path.clone();
    let up_file = paths.uploaders_config_file_for(&cfg);
    let mut hk = HotkeysConfig::default();
    let mut up = UploadersConfig::default();

    let files = [app_file.clone(), hk_file.clone(), up_file.clone()];
    let refs: Vec<&Path> = files.iter().map(PathBuf::as_path).collect();
    let mut outcome = Outcome {
        backup: transfer::backup_files(&paths.backup_folder(), "Before-reset", &refs)?,
        ..Outcome::default()
    };

    for file in &files {
        if file.exists() {
            std::fs::remove_file(file)?;
        }
    }
    let backup = paths.backup_folder();
    cfg.application_version = SHAREX_VERSION.into();
    settings::save_private(&cfg, &app_file, Some(&backup))
        .map_err(|e| TransferError::Io(std::io::Error::other(format!("{e:#}"))))?;
    hk.application_version = SHAREX_VERSION.into();
    settings::save_private(&hk, &hk_file, Some(&backup))
        .map_err(|e| TransferError::Io(std::io::Error::other(format!("{e:#}"))))?;
    up.save(&up_file, Some(&backup))
        .map_err(|e| TransferError::Io(std::io::Error::other(format!("{e:#}"))))?;

    let routes: FileTypeRouteTable = settings::load(&routes_file, None);
    outcome.default_account_instances = routes
        .instances
        .iter()
        .filter(|i| i.secret_ref.is_none())
        .map(|i| i.name.clone())
        .collect();
    let upload_disabled = sharex_core::sys::disable_upload_policy();
    sharex_core::settings::compat::application_config(&mut cfg, upload_disabled);
    sharex_core::settings::compat::hotkeys_config(
        &mut hk,
        &cfg.application_version,
        upload_disabled,
    );
    Ok((outcome, cfg, hk))
}

fn done_message(first: String, outcome: &Outcome) -> String {
    let mut lines = vec![first];
    if let Some(folder) = &outcome.backup {
        lines.push(
            tr(m::SettingsTransfer_SettingsBackedUpTo).replace("{0}", &folder.to_string_lossy()),
        );
    }
    if outcome.history_skipped {
        lines.push(tr(m::SettingsTransfer_HistoryNotImported).to_owned());
    }
    if !outcome.default_account_instances.is_empty() {
        lines.push(
            tr(m::SettingsTransfer_ResetDefaultAccount)
                .replace("{0}", &outcome.default_account_instances.join(", ")),
        );
    }
    if !outcome.needs_credentials.is_empty() {
        lines.push(
            tr(m::SettingsTransfer_NeedsCredentials)
                .replace("{0}", &outcome.needs_credentials.join(", ")),
        );
    }
    lines.join("\n")
}

fn suggested_name() -> String {
    let machine = std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .unwrap_or_default();
    let machine: String = machine
        .to_lowercase()
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    let machine = if machine.is_empty() {
        String::new()
    } else {
        format!("{machine}-")
    };
    format!("ShareX-{SHAREX_VERSION}-{machine}backup.{ARCHIVE_EXTENSION}")
}

/// The Export and import card on the Settings page.
pub(crate) fn backup_card(
    t: ShareXTheme,
    store: AppStore,
    on_reload: impl Fn() + Copy + 'static,
) -> View {
    let export_settings = signal(true);
    let export_history = signal(true);
    let busy = signal(false);
    let confirm_reset = signal(false);
    let status = signal(String::new());

    let can_export = move || !busy.get() && (export_settings.get() || export_history.get());
    let can_other = move || !busy.get();

    let export_btn = view()
        .opacity(move || if can_export() { 1.0_f32 } else { 0.45_f32 })
        .child(action_button(
            t,
            tr(m::ApplicationSettingsWindow_Export),
            ActionVariant::Secondary,
            move || {
                if !can_export() || headless() {
                    return;
                }
                let Some(dir) = config_dir() else { return };
                let entries = if export_settings.get_untracked() {
                    match export_entries_from_dir(&dir, &store.hotkeys.get_untracked()) {
                        Ok(e) => e,
                        Err(e) => {
                            let detail = tr(m::SettingManager_ExportBackupError)
                                .replace("{0}", &e.to_string());
                            status.set(
                                tr(m::ApplicationSettingsWindow_BackupExportFailed).to_owned(),
                            );
                            crate::flow_diagnostics::open_error_window(
                                store,
                                crate::flow_diagnostics::ErrorSession {
                                    title: tr(m::SettingManager_ErrorTitle).to_owned(),
                                    message: detail,
                                    log_file: None,
                                    bug_report_url: None,
                                    unhandled_exception: false,
                                },
                            );
                            return;
                        }
                    }
                } else {
                    Vec::new()
                };
                let history_db = export_history
                    .get_untracked()
                    .then(capture_service::history_db_path);
                let mut dialog =
                    SaveDialog::new()
                        .file_name(suggested_name())
                        .filter(FileFilter::new(
                            tr(m::ApplicationSettingsWindow_ShareXBackup),
                            [ARCHIVE_EXTENSION],
                        ));
                if let Some(start) = dirs::document_dir().or_else(dirs::home_dir) {
                    dialog = dialog.directory(start);
                }
                let picked = pick_save_path(dialog);
                spawn(async move {
                    let Ok(Some(path)) = picked.await else { return };
                    busy.set(true);
                    status.set(tr(m::ApplicationSettingsWindow_ExportingBackup).to_owned());
                    match export_archive_to(&path, entries, history_db.as_deref()) {
                        Ok(()) => status.set(
                            tr(m::ApplicationSettingsWindow_BackupExportedTo)
                                .replace("{0}", &path.to_string_lossy()),
                        ),
                        Err(e) => {
                            let detail = tr(m::SettingManager_ExportBackupError)
                                .replace("{0}", &e.to_string());
                            status.set(
                                tr(m::ApplicationSettingsWindow_BackupExportFailed).to_owned(),
                            );
                            crate::flow_diagnostics::open_error_window(
                                store,
                                crate::flow_diagnostics::ErrorSession {
                                    title: tr(m::SettingManager_ErrorTitle).to_owned(),
                                    message: detail,
                                    log_file: None,
                                    bug_report_url: None,
                                    unhandled_exception: false,
                                },
                            );
                        }
                    }
                    busy.set(false);
                });
            },
        ));

    let import_btn = view()
        .opacity(move || if can_other() { 1.0_f32 } else { 0.45_f32 })
        .child(action_button(
            t,
            tr(m::ApplicationSettingsWindow_Import),
            ActionVariant::Secondary,
            move || {
                if !can_other() || headless() {
                    return;
                }
                let picked = pick_paths(
                    OpenDialog::files()
                        .title(tr(m::ApplicationSettingsWindow_ImportShareXBackup))
                        .filter(FileFilter::new(
                            tr(m::ApplicationSettingsWindow_ShareXBackup),
                            [ARCHIVE_EXTENSION],
                        )),
                );
                spawn(async move {
                    let Ok(Some(paths)) = picked.await else {
                        return;
                    };
                    let Some(path) = paths.into_iter().next().filter(|p| p.is_file()) else {
                        return;
                    };
                    let Some(dir) = config_dir() else { return };
                    busy.set(true);
                    status.set(tr(m::ApplicationSettingsWindow_ImportingBackup).to_owned());
                    let secrets = PlatformSecretStore::for_personal_folder(&dir);
                    match prepare_import(&path).and_then(|p| apply_import_in(&dir, p, &secrets)) {
                        Ok((outcome, _cfg, hk)) => {
                            crate::desktop_integration::warn_on_next_registration();
                            store.hotkeys.set(hk.hotkeys);
                            crate::settings_app::apply_saved(t);
                            on_reload();
                            status.set(done_message(
                                tr(m::ApplicationSettingsWindow_BackupImportedFrom)
                                    .replace("{0}", &path.to_string_lossy()),
                                &outcome,
                            ));
                        }
                        Err(e) => {
                            let detail = tr(m::SettingManager_ImportBackupError)
                                .replace("{0}", &e.to_string());
                            status.set(
                                tr(m::ApplicationSettingsWindow_BackupImportFailed).to_owned(),
                            );
                            crate::flow_diagnostics::open_error_window(
                                store,
                                crate::flow_diagnostics::ErrorSession {
                                    title: tr(m::SettingManager_ErrorTitle).to_owned(),
                                    message: detail,
                                    log_file: None,
                                    bug_report_url: None,
                                    unhandled_exception: false,
                                },
                            );
                        }
                    }
                    busy.set(false);
                });
            },
        ));

    let reset_btn = view()
        .opacity(move || if can_other() { 1.0_f32 } else { 0.45_f32 })
        .child(action_button(
            t,
            tr(m::ApplicationSettingsWindow_ResetSettings),
            ActionVariant::Secondary,
            move || {
                if can_other() {
                    confirm_reset.set(true);
                }
            },
        ));

    let reset_confirm = move || {
        card(t)
            .child(section_heading(t, format!("ShareX - {}", tr(m::Confirmation))))
            .child(hint_text(t, || {
                format!(
                    "{}\n{}",
                    tr(m::ApplicationSettingsForm_btnResetSettings_Click_WouldYouLikeToResetShareXSettings),
                    tr(m::SettingsTransfer_ResetKeepsDestinations)
                )
            }))
            .child(
                view()
                    .flex_row()
                    .gap_2()
                    .child(action_button(t, tr(m::ApplicationSettingsWindow_Cancel), ActionVariant::Secondary, move || {
                        confirm_reset.set(false);
                    }))
                    .child(action_button(t, tr(m::ApplicationSettingsWindow_Reset), ActionVariant::Primary, move || {
                        confirm_reset.set(false);
                        if headless() {
                            let cfg = ApplicationConfig::default();
                            store.hotkeys.set(HotkeysConfig::default().hotkeys);
                            let _ = cfg;
                            on_reload();
                            status.set(format!("{} {}", tr(m::ApplicationSettingsWindow_SettingsReset), tr(m::SettingsTransfer_ResetKeepsDestinations)));
                            return;
                        }
                        let Some(dir) = config_dir() else { return };
                        match reset_in(&dir) {
                            Ok((outcome, _cfg, hk)) => {
                                store.hotkeys.set(hk.hotkeys);
                                crate::settings_app::apply_saved(t);
                                on_reload();
                                let first = format!("{} {}", tr(m::ApplicationSettingsWindow_SettingsReset), tr(m::SettingsTransfer_ResetKeepsDestinations));
                                status.set(done_message(first, &outcome));
                            }
                            Err(e) => status.set(e.to_string()),
                        }
                    })),
            )
    };

    let _ = load_app_config;
    card(t)
        .child(section_heading(t, tr(m::ApplicationSettingsWindow_ExportAndImport)))
        .child(hint_text(t, || tr(m::ApplicationSettingsWindow_DoNotShareAnExportedBackupItCanContainPrivateInformationSuchAsAccountDetailsAndUploadHistory).to_owned()))
        .child(hint_text(t, || tr(m::SettingsTransfer_SecretsNotIncluded).to_owned()))
        .child(
            view()
                .flex_row()
                .gap_4()
                .child(setting_toggle_row(t, tr(m::ApplicationSettingsWindow_Settings), move || export_settings.get(), move |v| export_settings.set(v)))
                .child(setting_toggle_row(t, tr(m::ApplicationSettingsWindow_History), move || export_history.get(), move |v| export_history.set(v))),
        )
        .child(view().flex_row().gap_2().child(export_btn).child(import_btn).child(reset_btn))
        .child(when(move || confirm_reset.get(), reset_confirm))
        .child(when(move || !status.get().is_empty(), move || hint_text(t, move || status.get())))
}

#[cfg(test)]
mod tests {
    use super::*;
    use sharex_uploaders::oauth::secrets::MemorySecretStore;

    #[test]
    fn export_import_and_reset_round_trip_in_temp_dir() {
        let dir = std::env::temp_dir().join(format!("sharex_nsh_backup_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut cfg = ApplicationConfig::default();
        cfg.upload_limit = 7;
        settings::save(&cfg, &dir.join(APPLICATION_CONFIG_NAME), None).unwrap();

        let archive = dir.join("test.sxb");
        let entries = export_entries_from_dir(&dir, &[]).unwrap();
        export_archive_to(&archive, entries, None).unwrap();

        cfg.upload_limit = 1;
        settings::save(&cfg, &dir.join(APPLICATION_CONFIG_NAME), None).unwrap();

        let prepared = prepare_import(&archive).unwrap();
        let secrets = MemorySecretStore::new();
        let (outcome, imported_cfg, _) = apply_import_in(&dir, prepared, &secrets).unwrap();
        assert!(outcome.backup.is_some());
        assert_eq!(imported_cfg.upload_limit, 7);

        let (reset_outcome, reset_cfg, _) = reset_in(&dir).unwrap();
        assert!(reset_outcome.backup.is_some());
        assert_eq!(
            reset_cfg.upload_limit,
            ApplicationConfig::default().upload_limit
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
