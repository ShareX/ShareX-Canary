//! Safe importer for ShareX / ShareX-Lite `UploadersConfig.json` files.
//!
//! Decrypts ShareX/ShareX-Lite encrypted credential fields in memory (both Linux
//! AES-256-GCM `$DPAPIEncrypted$` blobs keyed by `~/.config/ShareX/secret.key` and
//! `$ShareXSecretStore$<id>` entries via `sharex_uploaders::legacy_secrets::unprotect`),
//! creates named `DestinationInstance`s in `FileTypeRoutes.json`, and immediately seals
//! every secret into ShareX Canary's `PlatformSecretStore` so plaintext credentials are
//! never written to `FileTypeRoutes.json` or logged.

use std::path::{Path, PathBuf};

use aes_gcm::{
    Aes256Gcm, Nonce,
    aead::{Aead, KeyInit},
};
use base64::Engine as _;
use serde_json::Value;
use sharex_uploaders::{
    UploadersConfig,
    legacy_secrets::{PREFIX as DPAPI_PREFIX, STORE_PREFIX, unprotect},
    oauth::secrets::SecretStore,
    routes::FileTypeRouteTable,
};

use crate::destination_catalog::unique_instance_name;

/// Summary of an import run from a legacy `UploadersConfig.json`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ImportSummary {
    pub(crate) imported_names: Vec<String>,
    pub(crate) first_instance_id: Option<String>,
}

/// Default location of ShareX / ShareX-Lite's `UploadersConfig.json` (`~/Documents/ShareX/UploadersConfig.json`).
pub(crate) fn default_sharex_uploaders_path() -> Option<PathBuf> {
    let candidate = dirs::document_dir()?
        .join("ShareX")
        .join("UploadersConfig.json");
    candidate.is_file().then_some(candidate)
}

/// Default location of ShareX-Lite's 32-byte Linux AES-256-GCM key (`~/.config/ShareX/secret.key`).
pub(crate) fn default_sharex_secret_key_path() -> Option<PathBuf> {
    let candidate = dirs::config_dir()?.join("ShareX").join("secret.key");
    candidate.is_file().then_some(candidate)
}

/// Decrypts a ShareX-Lite Linux `$DPAPIEncrypted$<base64>` payload using a 32-byte AES-256-GCM key.
///
/// Layout written by ShareX-Lite: `[nonce: 12][tag: 16][ciphertext: N]`.
/// `aes-gcm` expects `[ciphertext: N][tag: 16]`, so we reorder in memory before decrypting.
pub(crate) fn decrypt_sharex_aes_gcm(blob_b64: &str, key_bytes: &[u8]) -> Option<String> {
    if key_bytes.len() != 32 {
        return None;
    }
    let clean: String = blob_b64
        .chars()
        .filter(|c| !c.is_ascii_whitespace())
        .collect();
    let raw = base64::engine::general_purpose::STANDARD
        .decode(&clean)
        .ok()?;
    if raw.len() < 28 {
        return None;
    }
    let nonce_bytes = &raw[..12];
    let tag_bytes = &raw[12..28];
    let ciphertext = &raw[28..];

    let mut combined = Vec::with_capacity(ciphertext.len() + tag_bytes.len());
    combined.extend_from_slice(ciphertext);
    combined.extend_from_slice(tag_bytes);

    let cipher = Aes256Gcm::new_from_slice(key_bytes).ok()?;
    let nonce = Nonce::try_from(nonce_bytes).ok()?;
    let plaintext = cipher.decrypt(&nonce, combined.as_slice()).ok()?;
    String::from_utf8(plaintext).ok()
}

/// Resolves a single string value from a legacy `UploadersConfig.json` in memory.
///
/// Unreadable encrypted blobs return `None` so encrypted markers are never stored as literal credentials.
pub(crate) fn resolve_legacy_secret(raw: &str, key_bytes: Option<&[u8]>) -> Option<String> {
    if let Some(payload) = raw.strip_prefix(DPAPI_PREFIX) {
        let decrypted = key_bytes
            .and_then(|k| decrypt_sharex_aes_gcm(payload, k))
            .or_else(|| unprotect(raw))?;
        if decrypted.starts_with(STORE_PREFIX) {
            return unprotect(&decrypted);
        }
        return Some(decrypted);
    }
    if raw.starts_with(STORE_PREFIX) {
        return unprotect(raw);
    }
    Some(raw.to_owned())
}

fn unprotect_json_value(val: &mut Value, key_bytes: Option<&[u8]>) {
    match val {
        Value::String(s) => {
            if s.starts_with(DPAPI_PREFIX) || s.starts_with(STORE_PREFIX) {
                match resolve_legacy_secret(s, key_bytes) {
                    Some(plain) => *s = plain,
                    None => s.clear(),
                }
            }
        }
        Value::Array(arr) => {
            for item in arr {
                unprotect_json_value(item, key_bytes);
            }
        }
        Value::Object(map) => {
            for v in map.values_mut() {
                unprotect_json_value(v, key_bytes);
            }
        }
        _ => {}
    }
}

fn non_empty(opt: Option<&str>) -> bool {
    opt.is_some_and(|s| !s.trim().is_empty())
}

/// Imports configured destinations from a ShareX / ShareX-Lite `UploadersConfig.json` file on disk.
pub(crate) fn import_uploaders_config_file(
    path: &Path,
    table: &mut FileTypeRouteTable,
    secrets: &dyn SecretStore,
) -> Result<ImportSummary, String> {
    let raw_json = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let key_bytes = default_sharex_secret_key_path().and_then(|p| std::fs::read(p).ok());
    import_uploaders_config_json(&raw_json, key_bytes.as_deref(), table, secrets)
}

/// Imports configured destinations from raw `UploadersConfig.json` text into `table`,
/// sealing all imported credentials into `secrets`.
pub(crate) fn import_uploaders_config_json(
    raw_json: &str,
    secret_key: Option<&[u8]>,
    table: &mut FileTypeRouteTable,
    secrets: &dyn SecretStore,
) -> Result<ImportSummary, String> {
    let mut parsed: Value = serde_json::from_str(raw_json).map_err(|e| e.to_string())?;
    unprotect_json_value(&mut parsed, secret_key);

    let cfg: UploadersConfig = serde_json::from_value(parsed).map_err(|e| e.to_string())?;
    let mut summary = ImportSummary::default();

    let mut add_one =
        |base_name: &str, uploader: &str, source_cfg: &UploadersConfig| -> Result<(), String> {
            let name = unique_instance_name(&table.instances, base_name);
            let inst =
                table.add_instance_from_config(&name, uploader, source_cfg, None, Some(secrets))?;
            if summary.first_instance_id.is_none() {
                summary.first_instance_id = Some(inst.id.clone());
            }
            summary.imported_names.push(inst.name);
            Ok(())
        };

    // 1. Amazon S3
    let s3 = &cfg.amazon_s3_settings;
    if non_empty(s3.bucket.as_deref())
        || non_empty(s3.access_key_id.as_deref())
        || non_empty(s3.secret_access_key.as_deref())
        || non_empty(s3.custom_domain.as_deref())
    {
        let label = s3
            .custom_domain
            .as_deref()
            .filter(|d| !d.trim().is_empty())
            .map(|d| format!("Amazon S3 ({})", d.trim()))
            .or_else(|| {
                s3.bucket
                    .as_deref()
                    .filter(|b| !b.trim().is_empty())
                    .map(|b| format!("Amazon S3 ({})", b.trim()))
            })
            .unwrap_or_else(|| "Amazon S3".to_string());
        add_one(&label, "AmazonS3", &cfg)?;
    }

    // 2. img.fish
    if !cfg.img_fish_settings.api_key.trim().is_empty() {
        add_one("img.fish", "ImgFish", &cfg)?;
    }

    // 3. Backblaze B2
    if !cfg.b2_bucket_name.trim().is_empty()
        || !cfg.b2_application_key_id.trim().is_empty()
        || !cfg.b2_application_key.trim().is_empty()
    {
        add_one("Backblaze B2", "BackblazeB2", &cfg)?;
    }

    // 4. Azure Storage
    if !cfg.azure_storage_account_name.trim().is_empty()
        || !cfg.azure_storage_account_access_key.trim().is_empty()
    {
        add_one("Azure Storage", "AzureStorage", &cfg)?;
    }

    // 5. Immich
    if !cfg.immich_url.trim().is_empty() || !cfg.immich_api_key.trim().is_empty() {
        add_one("Immich", "Immich", &cfg)?;
    }

    // 6. ownCloud / Nextcloud
    if !cfg.own_cloud_host.trim().is_empty() && !cfg.own_cloud_username.trim().is_empty() {
        add_one("ownCloud", "OwnCloud", &cfg)?;
    }

    // 7. FTP accounts (import each account with a non-empty host)
    for (idx, acc) in cfg.ftp_account_list.iter().enumerate() {
        if !non_empty(acc.host.as_deref()) {
            continue;
        }
        let mut single_cfg = cfg.clone();
        single_cfg.ftp_selected_image = idx as i32;
        single_cfg.ftp_selected_text = idx as i32;
        single_cfg.ftp_selected_file = idx as i32;
        let label = acc
            .name
            .as_deref()
            .filter(|n| !n.trim().is_empty())
            .map(|n| format!("FTP ({})", n.trim()))
            .unwrap_or_else(|| "FTP".to_string());
        add_one(&label, "FTP", &single_cfg)?;
    }

    // 8. Pastebin (when user key or login is configured)
    if non_empty(cfg.pastebin_settings.user_key.as_deref())
        || non_empty(cfg.pastebin_settings.username.as_deref())
    {
        add_one("Pastebin", "Pastebin", &cfg)?;
    }

    // Final guarantee: no inline plaintext secrets remain anywhere in the table.
    let _ = table.seal_inline_secrets(secrets)?;

    Ok(summary)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sharex_uploaders::oauth::secrets::MemorySecretStore;

    fn encrypt_sharex_lite_blob(
        plaintext: &str,
        key_bytes: &[u8; 32],
        nonce_bytes: &[u8; 12],
    ) -> String {
        let cipher = Aes256Gcm::new_from_slice(key_bytes).unwrap();
        let nonce = Nonce::try_from(nonce_bytes.as_slice()).unwrap();
        let ct_and_tag = cipher.encrypt(&nonce, plaintext.as_bytes()).unwrap();
        let split = ct_and_tag.len() - 16;
        let (ct, tag) = ct_and_tag.split_at(split);
        let mut wire = Vec::with_capacity(12 + 16 + ct.len());
        wire.extend_from_slice(nonce_bytes);
        wire.extend_from_slice(tag);
        wire.extend_from_slice(ct);
        format!(
            "{DPAPI_PREFIX}{}",
            base64::engine::general_purpose::STANDARD.encode(wire)
        )
    }

    #[test]
    fn aes_gcm_decrypt_and_import_seals_secrets_without_plaintext_in_table() {
        let key = [0x42u8; 32];
        let nonce_s3 = [0x11u8; 12];
        let nonce_fish = [0x22u8; 12];
        let s3_secret = "super-secret-s3-key-12345";
        let fish_key = "img-fish-secret-token-98765";

        let raw_json = serde_json::json!({
            "AmazonS3Settings": {
                "AccessKeyID": "AKIAEXAMPLE123",
                "SecretAccessKey": encrypt_sharex_lite_blob(s3_secret, &key, &nonce_s3),
                "Endpoint": "s3.ap-southeast-2.amazonaws.com",
                "Region": "ap-southeast-2",
                "Bucket": "mike-sharex-bucket",
                "ObjectPrefix": "ShareX/%y/%mo",
                "UseCustomCNAME": true,
                "CustomDomain": "mike.getsharex.com"
            },
            "ImgFishSettings": {
                "APIKey": encrypt_sharex_lite_blob(fish_key, &key, &nonce_fish)
            }
        })
        .to_string();

        let mut table = FileTypeRouteTable::default();
        let secrets = MemorySecretStore::default();
        let summary = import_uploaders_config_json(&raw_json, Some(&key), &mut table, &secrets)
            .expect("import succeeds");

        assert_eq!(summary.imported_names.len(), 2);
        assert!(
            summary
                .imported_names
                .iter()
                .any(|n| n.contains("Amazon S3"))
        );
        assert!(summary.imported_names.iter().any(|n| n == "img.fish"));

        // Plaintext secrets must NEVER appear in serialized FileTypeRoutes.json.
        let serialized = serde_json::to_string(&table).unwrap();
        assert!(
            !serialized.contains(s3_secret),
            "S3 secret leaked into table JSON"
        );
        assert!(
            !serialized.contains(fish_key),
            "img.fish API key leaked into table JSON"
        );

        // Unsealing via the secret store must recover the exact original secrets.
        let s3_inst = table
            .instances
            .iter()
            .find(|i| i.uploader == "AmazonS3")
            .unwrap();
        let s3_secrets = sharex_uploaders::instances::load_instance_secrets(
            &secrets,
            s3_inst.secret_ref.as_deref(),
        )
        .unwrap();
        assert_eq!(
            s3_secrets.get("SecretAccessKey").map(String::as_str),
            Some(s3_secret)
        );

        let fish_inst = table
            .instances
            .iter()
            .find(|i| i.uploader == "ImgFish")
            .unwrap();
        let fish_secrets = sharex_uploaders::instances::load_instance_secrets(
            &secrets,
            fish_inst.secret_ref.as_deref(),
        )
        .unwrap();
        assert_eq!(
            fish_secrets.get("APIKey").map(String::as_str),
            Some(fish_key)
        );
    }

    #[test]
    fn invalid_dpapi_blob_is_cleared_never_stored_literally() {
        let mut table = FileTypeRouteTable::default();
        let secrets = MemorySecretStore::default();
        let raw_json = serde_json::json!({
            "AmazonS3Settings": {
                "AccessKeyID": "AKIAEXAMPLE123",
                "SecretAccessKey": "$DPAPIEncrypted$not-valid-for-this-key",
                "Bucket": "test-bucket"
            }
        })
        .to_string();
        let key = [0x99u8; 32];
        let summary =
            import_uploaders_config_json(&raw_json, Some(&key), &mut table, &secrets).unwrap();
        assert_eq!(summary.imported_names.len(), 1);
        let serialized = serde_json::to_string(&table).unwrap();
        assert!(!serialized.contains("$DPAPIEncrypted$"));
    }

    #[test]
    fn duplicate_s3_instance_routes_images_and_text_independently_with_isolated_secrets() {
        use sharex_uploaders::{
            DataKind, Destinations,
            instances::{FileTypeRef, PremadeFileType},
            routes::{RouteOutcome, RouteTarget, resolve_upload_route_for_task},
        };

        let key = [0x55u8; 32];
        let raw_json = serde_json::json!({
            "AmazonS3Settings": {
                "AccessKeyID": "AKIAIMAGES",
                "SecretAccessKey": encrypt_sharex_lite_blob("s3-shared-secret", &key, &[0x33u8; 12]),
                "Endpoint": "s3.ap-southeast-2.amazonaws.com",
                "Region": "ap-southeast-2",
                "Bucket": "mike-sharex-bucket",
                "ObjectPrefix": "images/%y/%mo",
                "CustomDomain": "mike.getsharex.com"
            }
        })
        .to_string();

        let mut table = FileTypeRouteTable::default();
        let secrets = MemorySecretStore::default();
        let summary =
            import_uploaders_config_json(&raw_json, Some(&key), &mut table, &secrets).unwrap();
        let img_id = summary.first_instance_id.unwrap();

        let text_copy = table
            .duplicate_instance(&img_id, Some("Amazon S3 (Text)"), Some(&secrets))
            .expect("duplicate succeeds");
        assert_ne!(text_copy.id, img_id);
        assert_ne!(
            text_copy.secret_ref,
            table.instance_by_id(&img_id).unwrap().secret_ref
        );

        // Customize ObjectPrefix on the duplicate without affecting the original.
        if let Some(inst) = table.instances.iter_mut().find(|i| i.id == text_copy.id) {
            inst.settings["ObjectPrefix"] = Value::String("text/%y/%mo".into());
        }
        assert_eq!(
            table
                .instance_by_id(&img_id)
                .unwrap()
                .settings
                .get("ObjectPrefix")
                .and_then(Value::as_str),
            Some("images/%y/%mo")
        );

        table
            .set_destination_route(FileTypeRef::Premade(PremadeFileType::Images), &img_id)
            .unwrap();
        table
            .set_destination_route(FileTypeRef::Premade(PremadeFileType::Text), &text_copy.id)
            .unwrap();

        let cfg = UploadersConfig::default();
        let dests = Destinations {
            image: "Imgur".into(),
            image_file: "Dropbox".into(),
            text: "Pastebin".into(),
            text_file: "Dropbox".into(),
            file: "Dropbox".into(),
            url_shortener: "Bitly".into(),
        };

        let img_route = resolve_upload_route_for_task(
            &cfg,
            &dests,
            &table,
            &[],
            &[],
            None,
            DataKind::Image,
            "shot.png",
        );
        let txt_route = resolve_upload_route_for_task(
            &cfg,
            &dests,
            &table,
            &[],
            &[],
            None,
            DataKind::Text,
            "notes.txt",
        );

        match img_route {
            RouteOutcome::Resolved(r) => {
                assert!(matches!(r.target, RouteTarget::Instance { ref id, .. } if id == &img_id))
            }
            other => panic!("expected resolved image route, got {other:?}"),
        }
        match txt_route {
            RouteOutcome::Resolved(r) => assert!(
                matches!(r.target, RouteTarget::Instance { ref id, .. } if id == &text_copy.id)
            ),
            other => panic!("expected resolved text route, got {other:?}"),
        }
    }
}
