//! Destination Extension registry and dispatcher (`ext:<provider-id>`).
//!
//! Keeps `sharex-uploaders` free of any JS/NSH runtime dependency: the actual NSH 0.11
//! QuickJS extension host lives in `sharex-destination-extensions` and installs itself via
//! [`install_dispatcher`] at startup.

use std::collections::HashMap;
use std::sync::{Arc, RwLock};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::http::Job;
use crate::instances::{DestinationInstance, PremadeFileType};
use crate::oauth::secrets::SecretStore;
use crate::result::UploadResult;

/// Prefix identifying an NSH extension destination provider in `DestinationInstance.uploader`.
pub const EXT_UPLOADER_PREFIX: &str = "ext:";

/// Returns the reverse-DNS provider ID if `uploader` names an extension destination (`ext:<id>`).
pub fn strip_ext_prefix(uploader: &str) -> Option<&str> {
    uploader.strip_prefix(EXT_UPLOADER_PREFIX).filter(|id| !id.trim().is_empty())
}

/// Formats a provider ID as a `DestinationInstance.uploader` identifier (`ext:<id>`).
pub fn ext_uploader_id(provider_id: &str) -> String {
    format!("{EXT_UPLOADER_PREFIX}{provider_id}")
}

/// Destination categories an extension provider may declare.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExtensionCategory {
    Image,
    Text,
    File,
    UrlShortener,
}

/// Input widget kind for a declarative extension settings field.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExtensionFieldKind {
    Text,
    Secret,
    Boolean,
    Number,
    Select,
}

/// Select option for [`ExtensionFieldKind::Select`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtensionFieldOption {
    pub value: String,
    pub label: String,
}

/// One setting field declared by a destination extension.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtensionFieldSpec {
    pub key: String,
    pub label: String,
    pub kind: ExtensionFieldKind,
    #[serde(default)]
    pub default_value: Option<Value>,
    #[serde(default)]
    pub required: bool,
    #[serde(default)]
    pub placeholder: Option<String>,
    #[serde(default)]
    pub options: Vec<ExtensionFieldOption>,
}

/// Metadata registered by an active NSH destination extension via `host.registerDestination(spec)`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtensionProviderMetadata {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub categories: Vec<ExtensionCategory>,
    #[serde(default)]
    pub fields: Vec<ExtensionFieldSpec>,
}

impl ExtensionProviderMetadata {
    /// Maximum [`PremadeFileType`] set this provider accepts based on its declared categories.
    pub fn max_accepts(&self) -> Vec<PremadeFileType> {
        if self.categories.is_empty() || self.categories.contains(&ExtensionCategory::File) {
            return PremadeFileType::ALL.to_vec();
        }
        let mut out = Vec::new();
        if self.categories.contains(&ExtensionCategory::Image) {
            out.push(PremadeFileType::Images);
        }
        if self.categories.contains(&ExtensionCategory::Text) {
            out.push(PremadeFileType::Text);
        }
        if out.is_empty() {
            PremadeFileType::ALL.to_vec()
        } else {
            out
        }
    }

    /// Builds the default JSON settings object from declared `fields`.
    pub fn default_settings(&self) -> Value {
        let mut map = Map::new();
        for f in &self.fields {
            let v = f.default_value.clone().unwrap_or_else(|| match f.kind {
                ExtensionFieldKind::Boolean => Value::Bool(false),
                ExtensionFieldKind::Number => Value::from(0),
                _ => Value::String(String::new()),
            });
            map.insert(f.key.clone(), v);
        }
        Value::Object(map)
    }

    /// Keys of fields marked `kind: "secret"` (stored in ShareX's OS keyring).
    pub fn secret_keys(&self) -> Vec<String> {
        self.fields
            .iter()
            .filter(|f| f.kind == ExtensionFieldKind::Secret)
            .map(|f| f.key.clone())
            .collect()
    }
}

/// Payload passed from `sharex-uploaders` to the installed [`ExtensionDestinationDispatcher`].
#[derive(Clone, Debug)]
pub struct ExtensionUploadRequest {
    pub provider_id: String,
    pub instance_id: String,
    pub instance_name: String,
    pub file_name: String,
    pub mime_type: String,
    pub data: Arc<[u8]>,
    pub settings: Value,
    pub secrets: HashMap<String, String>,
}

/// Trait implemented by `sharex-destination-extensions` (the NSH 0.11 QuickJS host).
pub trait ExtensionDestinationDispatcher: Send + Sync {
    fn list_providers(&self) -> Vec<ExtensionProviderMetadata>;
    fn provider(&self, provider_id: &str) -> Option<ExtensionProviderMetadata>;
    fn upload(&self, job: &Job, req: ExtensionUploadRequest) -> UploadResult;
}

static DISPATCHER: RwLock<Option<Arc<dyn ExtensionDestinationDispatcher>>> = RwLock::new(None);

/// Installs (or replaces) the process-wide destination extension dispatcher.
pub fn install_dispatcher(dispatcher: Arc<dyn ExtensionDestinationDispatcher>) {
    if let Ok(mut guard) = DISPATCHER.write() {
        *guard = Some(dispatcher);
    }
}

/// Clears the installed dispatcher (primarily for tests).
pub fn clear_dispatcher() {
    if let Ok(mut guard) = DISPATCHER.write() {
        *guard = None;
    }
}

fn current_dispatcher() -> Option<Arc<dyn ExtensionDestinationDispatcher>> {
    DISPATCHER.read().ok().and_then(|g| g.clone())
}

/// Returns all destination providers currently registered by active NSH extensions.
pub fn list_providers() -> Vec<ExtensionProviderMetadata> {
    current_dispatcher().map(|d| d.list_providers()).unwrap_or_default()
}

/// Looks up one registered extension provider by its reverse-DNS ID (without the `ext:` prefix).
pub fn provider(provider_id: &str) -> Option<ExtensionProviderMetadata> {
    current_dispatcher().and_then(|d| d.provider(provider_id))
}

/// Display name for an `ext:<id>` uploader identifier, falling back to `<id>` if not loaded.
pub fn display_name(uploader: &str) -> Option<String> {
    let id = strip_ext_prefix(uploader)?;
    Some(provider(id).map(|p| p.name).unwrap_or_else(|| id.to_string()))
}

/// Maximum accepted [`PremadeFileType`] list for an `ext:<id>` uploader identifier.
pub fn max_accepts_for(uploader: &str) -> Option<Vec<PremadeFileType>> {
    let id = strip_ext_prefix(uploader)?;
    Some(
        provider(id)
            .map(|p| p.max_accepts())
            .unwrap_or_else(|| PremadeFileType::ALL.to_vec()),
    )
}

/// Default settings JSON object for an `ext:<id>` uploader identifier.
pub fn default_settings_for(uploader: &str) -> Value {
    strip_ext_prefix(uploader)
        .and_then(provider)
        .map(|p| p.default_settings())
        .unwrap_or_else(|| Value::Object(Map::new()))
}

/// Loads any instance-scoped secrets for an extension destination from `SecretStore`.
pub fn load_extension_secrets(
    inst: &DestinationInstance,
    secret_store: Option<&dyn SecretStore>,
) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let Some(store) = secret_store else {
        return out;
    };
    let Some(ref secret_ref) = inst.secret_ref else {
        return out;
    };
    if let Ok(Some(raw)) = store.get(secret_ref)
        && let Ok(Value::Object(map)) = serde_json::from_str::<Value>(&raw)
    {
        for (k, v) in map {
            if let Some(s) = v.as_str() {
                out.insert(k, s.to_string());
            }
        }
    }
    out
}

/// Pre-flight validation for an extension destination instance (`required` fields).
pub fn validate_extension_instance(
    inst: &DestinationInstance,
    secret_store: Option<&dyn SecretStore>,
) -> Result<(), String> {
    let Some(provider_id) = strip_ext_prefix(&inst.uploader) else {
        return Err(format!("Not an extension destination: {}", inst.uploader));
    };
    let Some(meta) = provider(provider_id) else {
        return Err(format!(
            "Destination extension '{}' is not loaded.",
            provider_id
        ));
    };
    let secrets = load_extension_secrets(inst, secret_store);
    let obj = inst.settings.as_object();
    for field in &meta.fields {
        if !field.required {
            continue;
        }
        let has_value = if field.kind == ExtensionFieldKind::Secret {
            secrets
                .get(&field.key)
                .is_some_and(|s| !s.trim().is_empty())
                || obj
                    .and_then(|m| m.get(&field.key))
                    .and_then(Value::as_str)
                    .is_some_and(|s| !s.trim().is_empty() && s != crate::instance_secrets::SEALED_MARKER)
        } else {
            obj.and_then(|m| m.get(&field.key)).is_some_and(|v| match v {
                Value::Null => false,
                Value::String(s) => !s.trim().is_empty(),
                _ => true,
            })
        };
        if !has_value {
            return Err(format!(
                "{}: required setting '{}' is missing.",
                meta.name, field.label
            ));
        }
    }
    Ok(())
}

/// Dispatches an upload to the installed NSH extension runtime.
pub fn upload_to_extension(
    job: &Job,
    inst: &DestinationInstance,
    secret_store: Option<&dyn SecretStore>,
    provider_id: &str,
    data: Arc<[u8]>,
    file_name: &str,
) -> UploadResult {
    let Some(dispatcher) = current_dispatcher() else {
        return UploadResult::error(format!(
            "Destination extension runtime is not running (cannot upload to '{}').",
            provider_id
        ));
    };
    let secrets = load_extension_secrets(inst, secret_store);
    let mime_type = crate::http::mime_type(file_name).to_string();
    let req = ExtensionUploadRequest {
        provider_id: provider_id.to_string(),
        instance_id: inst.id.clone(),
        instance_name: inst.name.clone(),
        file_name: file_name.to_string(),
        mime_type,
        data,
        settings: inst.settings.clone(),
        secrets,
    };
    dispatcher.upload(job, req)
}
