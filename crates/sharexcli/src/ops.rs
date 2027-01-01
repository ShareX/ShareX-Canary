//! What `sharex instance|route|upload` and `sharexcli` both do: load the app's settings, pick the destination, and
//! upload. There is one upload path, here.

use sharex_core::AppPaths;
use sharex_core::settings::{self, ApplicationConfig, HotkeysConfig, TaskSettings};
use sharex_uploaders::extensions::{self, ExtensionProviderMetadata};
use sharex_uploaders::http::{Job, ProxySettings};
use sharex_uploaders::oauth::secrets::{PlatformSecretStore, SecretStore};
use sharex_uploaders::routes::{self, FileTypeRouteTable, RouteOutcome, RouteStore, RouteTarget};
use sharex_uploaders::{DataKind, NoInteraction, UploadResult, UploaderService, UploadersConfig, instances};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The app's settings and stores, loaded the way the app loads them.
pub struct Context {
    pub paths: AppPaths,
    pub app_config: ApplicationConfig,
    pub uploaders: UploadersConfig,
    pub routes: RouteStore,
    pub secrets: PlatformSecretStore,
}

impl Context {
    /// Loads the files the app reads ([`AppPaths::app_settings`]): `<local data>/sharex-canary` when installed,
    /// `<portable_base>/ShareX` in portable mode (`Portable` file or `-portable`/`-p`), or a temp folder with
    /// `-sandbox` (which reads and writes none of them).
    pub fn load(args: &[String]) -> Self {
        let paths = AppPaths::app_settings(args);
        // No `set_up_secret_store` here: the app sets up none for UploadersConfig.json, so a save that sealed its
        // values would leave the app with placeholders for its keys and tokens.
        let backup = paths.backup_folder();
        let app_config: ApplicationConfig = settings::load(&paths.application_config_file(), Some(&backup));
        // The app reads these from its settings folder only, whatever custom folders the settings name.
        let uploaders_path = paths.uploaders_config_file("", false);
        let uploaders = UploadersConfig::load(&uploaders_path, Some(&backup));
        let routes = RouteStore::load(paths.file_type_routes_file(""), paths.sandbox);
        let secrets = PlatformSecretStore::for_personal_folder(&paths.personal_folder);
        if !paths.sandbox {
            secrets.migrate_fallback();
        }
        // Credentials an earlier build wrote into FileTypeRoutes.json move to the secret store (R008 §3.9).
        if routes.snapshot().instances.iter().any(|i| instances::has_inline_secrets(&i.settings))
            && let Err(e) = routes.update(|t| t.seal_inline_secrets(&secrets))
        {
            eprintln!("Warning: {e}");
        }
        Self { paths, app_config, uploaders, routes, secrets }
    }
}

/// The extension provider `raw` names: `ext:<id>`, the id, or the last part of the id (`kovaforge`).
pub fn find_provider(raw: &str) -> Result<Option<ExtensionProviderMetadata>, String> {
    let wanted = extensions::strip_ext_prefix(raw).unwrap_or(raw);
    let providers = extensions::list_providers();
    if let Some(exact) = providers.iter().find(|p| p.id.eq_ignore_ascii_case(wanted)) {
        return Ok(Some(exact.clone()));
    }
    let short: Vec<&ExtensionProviderMetadata> =
        providers.iter().filter(|p| short_name(&p.id).eq_ignore_ascii_case(wanted)).collect();
    match short.as_slice() {
        [] => Ok(None),
        [one] => Ok(Some((*one).clone())),
        many => Err(format!(
            "'{raw}' names more than one extension: {}. Use the full id.",
            many.iter().map(|p| p.id.as_str()).collect::<Vec<_>>().join(", ")
        )),
    }
}

/// The last part of an extension id: `kovaforge` for `com.getsharex.dest.kovaforge`.
pub fn short_name(provider_id: &str) -> &str {
    provider_id.rsplit('.').next().unwrap_or(provider_id)
}

/// The uploader identifier an instance stores for `raw`: `CustomUploader`, a built-in service, or `ext:<id>`.
pub fn resolve_uploader_id(raw: &str) -> Result<String, String> {
    if raw.eq_ignore_ascii_case("CustomUploader") {
        return Ok("CustomUploader".to_string());
    }
    if let Some(service) = UploaderService::from_identifier(raw) {
        return Ok(service.identifier().to_string());
    }
    find_provider(raw)?
        .map(|p| extensions::ext_uploader_id(&p.id))
        .ok_or_else(|| format!("Unknown uploader type '{raw}'."))
}

pub fn data_kind_for(path: &Path, app_config: &ApplicationConfig, as_file: bool) -> DataKind {
    if as_file {
        return DataKind::File;
    }
    let ext = path.extension().and_then(|e| e.to_str()).map(|s| s.to_ascii_lowercase()).unwrap_or_default();
    if ext.is_empty() {
        return DataKind::File;
    }
    let adv = app_config.default_task_settings.advanced();
    if adv.image_extensions.iter().any(|e| e.eq_ignore_ascii_case(&ext)) {
        return DataKind::Image;
    }
    if adv.text_extensions.iter().any(|e| e.eq_ignore_ascii_case(&ext)) {
        return DataKind::Text;
    }
    DataKind::File
}

fn task_destinations(task: &TaskSettings) -> sharex_uploaders::Destinations {
    sharex_uploaders::Destinations {
        image: task.image_destination.clone(),
        image_file: task.image_file_destination.clone(),
        text: task.text_destination.clone(),
        text_file: task.text_file_destination.clone(),
        file: task.file_destination.clone(),
        url_shortener: task.url_shortener_destination.clone(),
    }
}

pub(crate) fn job_proxy(config: &ApplicationConfig) -> Option<ProxySettings> {
    Some(ProxySettings {
        method: config.other_str("ProxySettings.ProxyMethod"),
        host: config.other_str("ProxySettings.Host"),
        port: config.other_i64("ProxySettings.Port", 0),
        username: config.other_str("ProxySettings.Username"),
        password: config.other_str("ProxySettings.Password"),
    })
}

/// Why uploads are off, if they are: the system policy or the app's setting. These commands upload on their own,
/// without a task, so they check it themselves, before reading the file.
pub fn upload_disabled_message(context: &Context) -> Option<&'static str> {
    sharex_core::upload_policy::disabled_upload_message_for(
        sharex_core::sys::disable_upload_policy(),
        context.app_config.disable_upload,
    )
}

/// Where `file_name` would be uploaded, by the default task's settings and the routes.
pub fn resolve_route(
    context: &Context,
    table: &FileTypeRouteTable,
    file_name: &str,
    kind: DataKind,
    explicit: Option<&RouteTarget>,
) -> RouteOutcome {
    let task = &context.app_config.default_task_settings;
    routes::resolve_upload_route_for_task(
        &context.uploaders,
        &task_destinations(task),
        table,
        &task.route_overrides,
        &task.upload().uploader_filters,
        explicit,
        kind,
        file_name,
    )
}

/// Uploads `data` as `file_name` to the destination [`resolve_route`] picks, and saves a sign-in the upload refreshed.
pub fn upload(
    context: &Context,
    table: &FileTypeRouteTable,
    file_name: &str,
    data: Arc<[u8]>,
    kind: DataKind,
    explicit: Option<&RouteTarget>,
) -> UploadResult {
    let task = &context.app_config.default_task_settings;
    let job = Job {
        proxy: job_proxy(&context.app_config),
        known_hosts: context.paths.app_known_hosts_file(),
        ..Job::default()
    };
    let interaction: Arc<dyn sharex_uploaders::Interaction> = Arc::new(NoInteraction);
    // The text uploaders take the task's text format (`TaskReferenceHelper.TextFormat`), here the default task's.
    let uploaders =
        UploadersConfig { task_text_format: task.advanced().text_format, ..context.uploaders.clone() };
    let result = routes::upload_with_routes_for_task_with_secrets(
        &job,
        &uploaders,
        &task_destinations(task),
        table,
        Some(&context.secrets),
        &task.route_overrides,
        &task.upload().uploader_filters,
        explicit,
        kind,
        data,
        file_name,
        &interaction,
    );
    if let Some(refreshed) = &result.refreshed_oauth {
        store_refreshed_oauth(context, refreshed);
    }
    result
}

/// Saves a token a built-in uploader refreshed (#1799): the settings are read again, so whatever changed on disk
/// during the upload stays, and the token goes in only while the account still holds the one the upload started from.
///
/// The file is locked while it is read and written, so that the app cannot write it in between, and what the app wrote
/// in the meantime is merged in: the file never ends up pointing at a secret store entry that is gone (#1817).
fn store_refreshed_oauth(context: &Context, refreshed: &sharex_uploaders::oauth::RefreshedOAuth) {
    if context.paths.sandbox {
        return;
    }
    let backup = context.paths.backup_folder();
    let path = context.paths.uploaders_config_file("", false);
    let saved = sharex_uploaders::edit_uploaders_config(&path, Some(&backup), |current, report| {
        // Settings that came from a backup or the defaults are not written over a file that could not be read.
        report.unreadable.is_none() && refreshed.store_into(current)
    });
    if let Err(e) = saved {
        eprintln!("Warning: saving the refreshed sign-in failed: {e:#}");
    }
}

/// The route a `route set` wrote.
pub enum RouteSet {
    FileType { name: String, instance: String },
    Extension { extension: String, description: String, target: String },
}

impl RouteSet {
    pub fn summary(&self) -> String {
        match self {
            Self::FileType { name, instance } => format!("{name} -> {instance}"),
            Self::Extension { extension, description, target } => format!(".{extension} -> {description} ({target})"),
        }
    }
}

/// Routes a file type (premade or custom, #8868) to an instance, or else a file extension to any destination
/// (XerahS style, such as `md` or `tar.gz`).
pub fn set_route(context: &Context, key: &str, target: &str) -> Result<RouteSet, String> {
    let table = context.routes.snapshot();
    if let Some(file_type) = table.resolve_file_type(key) {
        let name = table.file_type_name(&file_type);
        context.routes.update(|t| t.set_destination_route(file_type, target))?;
        return Ok(RouteSet::FileType { name, instance: target.to_string() });
    }
    let resolved = RouteTarget::resolve_with_table(target, &context.uploaders, &table).map_err(|e| e.to_string())?;
    let extension = context.routes.set_route(key, &resolved)?;
    Ok(RouteSet::Extension { extension, description: resolved.describe(), target: resolved.canonical_target() })
}

/// What a `route remove` named.
pub enum RouteKey {
    FileType(String),
    Extension(String),
}

impl RouteKey {
    pub fn quoted(&self) -> String {
        match self {
            Self::FileType(name) => format!("'{name}'"),
            Self::Extension(extension) => format!(".{extension}"),
        }
    }
}

/// Removes a file type or extension route; `false` when there was none.
pub fn remove_route(context: &Context, key: &str) -> Result<(bool, RouteKey), String> {
    let table = context.routes.snapshot();
    if let Some(file_type) = table.resolve_file_type(key) {
        let name = table.file_type_name(&file_type);
        let removed = context.routes.update(|t| t.remove_destination_route(&file_type))?;
        return Ok((removed, RouteKey::FileType(name)));
    }
    let removed = context.routes.remove_route(key)?;
    Ok((removed, RouteKey::Extension(key.trim().trim_start_matches('.').to_string())))
}

/// What `route migrate` did.
pub enum Migration {
    Preview { summary: String },
    Applied { summary: String, changed: usize, hotkeys_path: PathBuf },
    Repaired { unmatched: Vec<String>, changed: usize, hotkeys_path: PathBuf },
}

/// A failed migration, with the report of what it would have done when it got that far.
pub struct MigrationError {
    pub summary: String,
    pub message: String,
}

impl From<String> for MigrationError {
    fn from(message: String) -> Self {
        Self { summary: String::new(), message }
    }
}

/// Seeds instances and routes from the classic destination settings: a dry run unless `apply`, or with `repair` the
/// hotkey overrides of a table migrated earlier.
pub fn migrate(context: &Context, apply: bool, repair: bool) -> Result<Migration, MigrationError> {
    let Context { paths, app_config, uploaders, routes: store, secrets } = context;
    let backup = paths.backup_folder();
    let hotkeys_path =
        paths.hotkeys_config_file("");
    if (apply || repair) && paths.sandbox {
        return Err("Sandbox mode does not save settings, so nothing was written.".to_string().into());
    }
    // Writes need the file as it is now; an unreadable one is an error, never replaced by defaults.
    let mut hotkeys: HotkeysConfig = if apply || repair {
        instances::read_hotkeys_strict(&hotkeys_path).map_err(|e| e.to_string())?
    } else {
        settings::load(&hotkeys_path, Some(&backup))
    };
    if repair {
        // A table migrated before hotkey overrides were written: run the migration like the preview (no
        // secrets stored) and put its overrides on the existing instances.
        let migrated = instances::migrate_from_legacy_with_secrets(app_config, &hotkeys, uploaders, None);
        let out = instances::repair_hotkeys_file(
            paths.sandbox,
            &hotkeys_path,
            Some(&backup),
            &mut hotkeys,
            &migrated,
            &store.snapshot(),
        )
        .map_err(|e| e.to_string())?;
        return Ok(Migration::Repaired { unmatched: out.unmatched, changed: out.changed, hotkeys_path });
    }
    if apply && let Err(e) = instances::check_table_is_unmigrated(&store.snapshot()) {
        return Err(format!("{e} If an earlier migration left your hotkeys without their destinations, run `sharex route migrate --repair-hotkeys`.").into());
    }
    // A dry run stores nothing: only --apply moves credentials into the secret store.
    let migrated = instances::migrate_from_legacy_with_secrets(
        app_config,
        &hotkeys,
        uploaders,
        apply.then_some(secrets as &dyn SecretStore),
    );
    let summary = migrated.report.format_summary();
    if !apply {
        return Ok(Migration::Preview { summary });
    }
    match instances::apply_migration(
        store,
        paths.sandbox,
        &hotkeys_path,
        Some(&backup),
        &mut hotkeys,
        &migrated,
        secrets,
    ) {
        Ok(changed) => Ok(Migration::Applied { summary, changed, hotkeys_path }),
        Err(e) => {
            Err(MigrationError { summary, message: format!("Failed to apply the migration, nothing was changed. {e}") })
        }
    }
}
