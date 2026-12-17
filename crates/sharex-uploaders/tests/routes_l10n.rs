use serde_json::json;
use sharex_core::settings::{ApplicationConfig, HotkeysConfig, TaskRouteOverride};
use sharex_l10n::{tr, uploaders as s};
use sharex_uploaders::config::UploadersConfig;
use sharex_uploaders::instance_validate::validate_target_config;
use sharex_uploaders::instances::{FileTypeRef, PremadeFileType, migrate_from_legacy};
use sharex_uploaders::routes::{
    FileTypeRoute, FileTypeRouteTable, RouteOutcome, RouteSource, RouteTarget, can_take_extension,
    resolve_upload_route_for_task, upload_routed_for_task_with_secrets,
};
use sharex_uploaders::{DataKind, Destinations, Job, NoInteraction};
use std::sync::Arc;

fn dests() -> Destinations {
    Destinations {
        image: "Imgur".into(),
        image_file: "Dropbox".into(),
        text: "Hastebin".into(),
        text_file: "Dropbox".into(),
        file: "AmazonS3".into(),
        url_shortener: "Isgd".into(),
    }
}

#[test]
fn routes_engine_messages_follow_selected_language() {
    sharex_l10n::set_language("de");
    let cfg = UploadersConfig::default();
    let d = dests();
    let mut table = FileTypeRouteTable::default();

    // Empty instance name -> German error.
    let empty_err = table.add_instance("   ", "AmazonS3", json!({}), None).unwrap_err();
    assert_eq!(empty_err, tr(s::DestinationInstance_Empty_name));
    assert!(!empty_err.contains("must not be empty"), "{empty_err}");

    // Duplicate, rename empty, missing instance, replacement errors -> German.
    let s3 = table.add_instance("S3 Media", "AmazonS3", json!({}), None).unwrap();
    let dup_err = table.add_instance("S3 Media", "AmazonS3", json!({}), None).unwrap_err();
    assert!(dup_err.contains("S3 Media") && dup_err.contains("existiert bereits"), "{dup_err}");

    let empty_rename = table.rename_instance(&s3.id, "").unwrap_err();
    assert_eq!(empty_rename, tr(s::DestinationInstance_Empty_new_name));

    let missing_err = table.rename_instance("missing", "Other").unwrap_err();
    assert!(missing_err.contains("missing") && missing_err.contains("passt zu"), "{missing_err}");

    // Cannot remove OtherFiles catch-all.
    table.set_destination_route(FileTypeRef::Premade(PremadeFileType::OtherFiles), &s3.id).unwrap();
    let remove_other = table.remove_destination_route(&FileTypeRef::Premade(PremadeFileType::OtherFiles)).unwrap_err();
    assert_eq!(remove_other, tr(s::Route_Other_files_cannot_remove));

    // In-use instance without replacement -> German, and names translated premade type ("Andere Dateien").
    let in_use = table.remove_instance(&s3.id, None, None).unwrap_err();
    assert!(in_use.contains("Andere Dateien"), "{in_use}");
    assert!(in_use.contains("Ersatzinstanz"), "{in_use}");

    // Invalid extension and incompatible category -> German.
    let bad_ext = can_take_extension(&RouteTarget::resolve("Imgur", &cfg).unwrap(), "bad/ext").unwrap_err();
    assert!(bad_ext.contains("keine gültige Dateierweiterung"), "{bad_ext}");

    let imgur = RouteTarget::resolve("Imgur", &cfg).unwrap();
    assert_eq!(imgur.category_label(), "Bild");
    assert_eq!(imgur.describe(), "Imgur (Bild)");
    let img_reject = can_take_extension(&imgur, "md").unwrap_err();
    assert!(img_reject.contains("Imgur (Bild)") && img_reject.contains("Bild-Uploader"), "{img_reject}");

    let gist = RouteTarget::resolve("Gist", &cfg).unwrap();
    assert_eq!(gist.category_label(), "Text");
    let txt_reject = can_take_extension(&gist, "png").unwrap_err();
    assert!(txt_reject.contains("Text-Uploader"), "{txt_reject}");

    // Target lookup error -> German.
    let not_found = RouteTarget::resolve("NoSuchUploader", &cfg).unwrap_err().to_string();
    assert!(not_found.contains("Kein Uploader passt zu"), "{not_found}");

    // Custom file type checks -> German.
    assert_eq!(table.add_custom_file_type("", &["png"]).unwrap_err(), tr(s::Route_Custom_file_type_empty_name));
    assert!(table.add_custom_file_type("Images", &["png"]).unwrap_err().contains("reserviert"));

    // Resolve rule descriptions & RouteSource -> German.
    table.set("md", &gist).unwrap();
    let RouteOutcome::Resolved(ext_res) =
        resolve_upload_route_for_task(&cfg, &d, &table, &[], &[], None, DataKind::File, "notes.md")
    else {
        panic!("expected resolved");
    };
    assert!(ext_res.rule_description.contains("Dateityp-Route für .md"), "{}", ext_res.rule_description);

    let overrides = vec![TaskRouteOverride {
        file_type: FileTypeRef::Premade(PremadeFileType::OtherFiles).to_key(),
        instance_id: Some(s3.id.clone()),
    }];
    let RouteOutcome::Resolved(task_res) =
        resolve_upload_route_for_task(&cfg, &d, &table, &overrides, &[], None, DataKind::File, "clip.bin")
    else {
        panic!("expected resolved");
    };
    assert_eq!(task_res.source, RouteSource::TaskOverride { file_type: "Andere Dateien".into() });
    assert!(task_res.rule_description.contains("Andere Dateien"), "{}", task_res.rule_description);

    let RouteOutcome::Resolved(cat_res) =
        resolve_upload_route_for_task(&cfg, &d, &FileTypeRouteTable::default(), &[], &[], None, DataKind::Image, "shot.png")
    else {
        panic!("expected resolved");
    };
    assert_eq!(cat_res.route_name.as_deref(), Some("Bild"));
    assert!(cat_res.rule_description.contains("Bild-Upload"), "{}", cat_res.rule_description);

    // Refused upload & broken route -> German.
    let mut broken_table = FileTypeRouteTable::default();
    broken_table.file_type_overrides.push(FileTypeRoute { extension: "log".into(), target: "custom:Missing".into() });
    let interaction: Arc<dyn sharex_uploaders::Interaction> = Arc::new(NoInteraction);
    let broken_out = upload_routed_for_task_with_secrets(
        &Job::default(),
        &cfg,
        &d,
        &broken_table,
        None,
        &[],
        &[],
        None,
        DataKind::File,
        Arc::from(b"hi".to_vec()),
        "app.log",
        &interaction,
    );
    assert!(broken_out.result.errors_text().contains("Es wurde nichts gesendet"), "{}", broken_out.result.errors_text());

    // instance_validate & MigrationReport -> German.
    let removed_target = RouteTarget::Instance { id: "missing-id".into(), name: "S3".into(), uploader: "AmazonS3".into() };
    let val_err = validate_target_config(&cfg, &table, None, &removed_target).unwrap_err();
    assert!(val_err.contains("wurde entfernt"), "{val_err}");

    let mig = migrate_from_legacy(&ApplicationConfig::default(), &HotkeysConfig::default(), &cfg);
    let summary = mig.report.format_summary();
    assert!(summary.contains("Erstellte Instanzen ("), "{summary}");
    assert!(summary.contains("Erstellte Routen ("), "{summary}");

    // Reset back to English.
    sharex_l10n::set_language("en");
}
