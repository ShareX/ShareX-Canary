use sharex_core::settings::UploaderFilter;
use sharex_uploaders::config::{AmazonS3Settings, UploadersConfig};
use sharex_uploaders::custom::{CustomUploaderDestinationType, CustomUploaderItem, InstancePickerPrompt};
use sharex_uploaders::instances::{FileTypeRef, PremadeFileType};
use sharex_uploaders::oauth::secrets::MemorySecretStore;
use sharex_uploaders::routes::{
    FileTypeRoute, FileTypeRouteTable, RouteOutcome, RouteSource, RouteStore, RouteTarget, can_take_extension,
    describe_with_category, normalize_extension, resolve_upload_route, upload_routed_for_task_with_secrets_as,
    upload_with_routes,
};
use sharex_uploaders::{DataKind, Destinations, Interaction, Job, NoInteraction, UploaderService};
use std::io::{Read as _, Write as _};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, SystemTime};

fn default_dests() -> Destinations {
    Destinations {
        image: "Imgur".into(),
        image_file: "Dropbox".into(),
        text: "Hastebin".into(),
        text_file: "Dropbox".into(),
        file: "AmazonS3".into(),
        url_shortener: "Isgd".into(),
    }
}

fn serve_once(body: &'static str) -> (String, Arc<Mutex<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let recorded = Arc::new(Mutex::new(String::new()));
    let rec = recorded.clone();
    thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut buf = Vec::new();
        let mut tmp = [0u8; 4096];
        let mut content_length = None;
        let mut header_end = None;
        loop {
            let n = stream.read(&mut tmp).unwrap();
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&tmp[..n]);
            if header_end.is_none()
                && let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n")
            {
                header_end = Some(pos + 4);
                let head = String::from_utf8_lossy(&buf[..pos]);
                for line in head.lines() {
                    if let Some((k, v)) = line.split_once(':')
                        && k.eq_ignore_ascii_case("content-length")
                    {
                        content_length = v.trim().parse::<usize>().ok();
                    }
                }
            }
            if let Some(end) = header_end
                && buf.len() >= end + content_length.unwrap_or(0)
            {
                break;
            }
        }
        *rec.lock().unwrap() = String::from_utf8_lossy(&buf).into_owned();
        let reply = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
        let _ = stream.write_all(reply.as_bytes());
    });
    (format!("http://{addr}"), recorded)
}

#[test]
fn route_wins_over_every_category_and_longest_extension_wins() {
    let mut cfg = UploadersConfig::default();
    cfg.custom_uploaders_list.push(CustomUploaderItem {
        name: "Docs Host".into(),
        destination_type: CustomUploaderDestinationType::FileUploader,
        request_url: "https://docs.example/upload".into(),
        ..Default::default()
    });
    let dests = default_dests();
    let docs = RouteTarget::resolve("Docs Host", &cfg).unwrap();
    let s3 = RouteTarget::resolve("AmazonS3", &cfg).unwrap();
    let b2 = RouteTarget::resolve("Backblaze B2", &cfg).unwrap();

    let mut table = FileTypeRouteTable::default();
    assert_eq!(table.set(".MD", &docs).unwrap(), "md");
    assert_eq!(table.set("gz", &s3).unwrap(), "gz");
    assert_eq!(table.set("tar.gz", &b2).unwrap(), "tar.gz");

    // Category-independent: .md goes to Docs Host whether uploaded as Text, File, or Image.
    for kind in [DataKind::Text, DataKind::File, DataKind::Image] {
        let out = resolve_upload_route(&cfg, &dests, &table, &[], None, kind, "/tmp/NOTES.MD");
        let RouteOutcome::Resolved(r) = out else { panic!("expected resolved") };
        assert_eq!(r.target, docs);
        assert_eq!(r.source, RouteSource::FileTypeRoute { extension: "md".into() });
    }

    // Bare name "md" or ".md" does not match extension "md".
    assert!(table.find_route("md").is_none());
    assert!(table.find_route(".md").is_none());
    assert!(table.find_route("notes.markdown").is_none());

    // Longest extension wins: backup.tar.gz -> Backblaze B2, log.gz -> Amazon S3.
    let RouteOutcome::Resolved(tgz) = resolve_upload_route(&cfg, &dests, &table, &[], None, DataKind::File, "backup.tar.gz") else {
        panic!("expected resolved")
    };
    assert_eq!(tgz.target, b2);
    let RouteOutcome::Resolved(gz) = resolve_upload_route(&cfg, &dests, &table, &[], None, DataKind::File, "log.gz") else {
        panic!("expected resolved")
    };
    assert_eq!(gz.target, s3);

    // Explicit per-upload override beats the route table.
    let dropbox = RouteTarget::resolve("Dropbox", &cfg).unwrap();
    let RouteOutcome::Resolved(exp) =
        resolve_upload_route(&cfg, &dests, &table, &[], Some(&dropbox), DataKind::File, "/tmp/notes.md")
    else {
        panic!("expected resolved")
    };
    assert_eq!(exp.target, dropbox);
    assert_eq!(exp.source, RouteSource::ExplicitOverride);

    // File type route beats legacy UploaderFilters.
    let filters = vec![UploaderFilter { uploader: "Dropbox".into(), extensions: vec!["md".into()], ..Default::default() }];
    let RouteOutcome::Resolved(over_filter) =
        resolve_upload_route(&cfg, &dests, &table, &filters, None, DataKind::File, "readme.md")
    else {
        panic!("expected resolved")
    };
    assert_eq!(over_filter.target, docs);
}

#[test]
fn compatibility_validation_bad_extensions_and_labels() {
    sharex_l10n::set_language("en");
    let cfg = UploadersConfig::default();
    let imgur = RouteTarget::resolve("Imgur", &cfg).unwrap();
    let gist = RouteTarget::resolve("Gist", &cfg).unwrap();
    let s3 = RouteTarget::resolve("AmazonS3", &cfg).unwrap();

    // Image uploader: images OK, Imgur video OK, markdown rejected.
    assert!(can_take_extension(&imgur, "PNG").is_ok());
    assert!(can_take_extension(&imgur, "webp").is_ok());
    assert!(can_take_extension(&imgur, "mp4").is_ok());
    assert!(can_take_extension(&imgur, "md").unwrap_err().contains("cannot take"));

    // Text uploader: md/json/rs OK, png rejected.
    assert!(can_take_extension(&gist, "md").is_ok());
    assert!(can_take_extension(&gist, "json").is_ok());
    assert!(can_take_extension(&gist, "rs").is_ok());
    assert!(can_take_extension(&gist, "png").unwrap_err().contains("cannot take"));

    // File uploader: everything OK including multi-part and exotic extensions.
    assert!(can_take_extension(&s3, "md").is_ok());
    assert!(can_take_extension(&s3, "tar.gz").is_ok());
    assert!(can_take_extension(&s3, "iso").is_ok());

    // Bad extensions rejected.
    for bad in ["", ".", "a/b", "a\\b", "*.md", "md.", "foo bar", "a..b"] {
        assert_eq!(normalize_extension(bad), None, "expected None for {bad:?}");
    }

    // Category labels never duplicate "(Category)".
    assert_eq!(describe_with_category("Docs (File)", "File"), "Docs (File)");
    assert_eq!(describe_with_category("Docs (file)", "File"), "Docs (file)");
    assert_eq!(describe_with_category("Amazon S3", "File"), "Amazon S3 (File)");
}

#[test]
fn renaming_preserves_multi_part_override_extension() {
    let cfg = UploadersConfig::default();
    let s3 = RouteTarget::resolve("AmazonS3", &cfg).unwrap();
    let mut table = FileTypeRouteTable::default();
    assert_eq!(table.extension_to_keep("/tmp/archive.my.bak"), "bak");

    table.set("my.bak", &s3).unwrap();
    assert_eq!(table.extension_to_keep("/tmp/archive.MY.BAK"), "MY.BAK");
    assert_eq!(table.extension_to_keep("/tmp/backup.TAR.GZ"), "TAR.GZ");
    assert_eq!(table.extension_to_keep("notes.md"), "md");
}

#[test]
fn broken_route_stops_instead_of_silently_redirecting() {
    sharex_l10n::set_language("en");
    let cfg = UploadersConfig::default();
    let dests = default_dests();
    let table = FileTypeRouteTable {
        file_type_overrides: vec![FileTypeRoute { extension: "md".into(), target: "custom:Removed Docs".into() }],
        ..Default::default()
    };
    let outcome = resolve_upload_route(&cfg, &dests, &table, &[], None, DataKind::File, "readme.md");
    assert_eq!(
        outcome,
        RouteOutcome::BrokenRoute { extension: "md".into(), missing_target: "custom:Removed Docs".into() }
    );

    let interaction: Arc<dyn sharex_uploaders::Interaction> = Arc::new(NoInteraction);
    let res = upload_with_routes(
        &Job::default(),
        &cfg,
        &dests,
        &table,
        &[],
        None,
        DataKind::File,
        Arc::from(b"# doc".to_vec()),
        "readme.md",
        &interaction,
    );
    assert!(!res.is_success && res.is_error());
    assert!(res.errors_text().contains("Removed Docs"), "{}", res.errors_text());
}

#[test]
fn end_to_end_custom_uploader_route_and_cross_process_sync() {
    let (server_url, recorded) = serve_once("https://docs.example/uploaded/readme.md");
    let mut cfg = UploadersConfig::default();
    cfg.custom_uploaders_list.push(CustomUploaderItem {
        name: "KovaForge Docs".into(),
        destination_type: CustomUploaderDestinationType::FileUploader,
        request_url: format!("{server_url}/docs"),
        body: sharex_uploaders::custom::CustomUploaderBody::Binary,
        ..Default::default()
    });
    let dests = default_dests();

    // Cross-process sync test using two RouteStore instances pointing at the same file.
    let dir = std::env::temp_dir().join(format!("sharex-routes-test-{}", sharex_uploaders::crypto::random_alphanumeric(10)));
    let path = dir.join("FileTypeRoutes.json");

    let app_store = RouteStore::load(&path, false);
    let cli_store = RouteStore::load(&path, false);

    // CLI adds `.md -> custom:KovaForge Docs`
    let docs_target = RouteTarget::resolve("KovaForge Docs", &cfg).unwrap();
    assert_eq!(cli_store.set_route(".MD", &docs_target).unwrap(), "md");
    // Bump mtime forward slightly so fast filesystems always register a distinct timestamp.
    let f = std::fs::File::options().write(true).open(&path).unwrap();
    f.set_times(std::fs::FileTimes::new().set_modified(SystemTime::now() + Duration::from_secs(2))).unwrap();

    // Running app sees the CLI's new route without restart!
    let app_table = app_store.snapshot();
    assert_eq!(app_table.file_type_overrides.len(), 1);
    assert_eq!(app_table.file_type_overrides[0].extension, "md");

    // App adds another route `.pdf -> AmazonS3`; CLI's `.md` route survives!
    let s3_target = RouteTarget::BuiltIn(UploaderService::File("AmazonS3"));
    assert_eq!(app_store.set_route("pdf", &s3_target).unwrap(), "pdf");
    let reloaded = RouteStore::load(&path, false).snapshot();
    assert_eq!(reloaded.file_type_overrides.len(), 2);
    assert_eq!(reloaded.file_type_overrides[0].extension, "md");
    assert_eq!(reloaded.file_type_overrides[1].extension, "pdf");

    // Upload a `.md` file as DataKind::Text AND verify it routes to the File custom uploader (KovaForge Docs)!
    let interaction: Arc<dyn sharex_uploaders::Interaction> = Arc::new(NoInteraction);
    let res = upload_with_routes(
        &Job::default(),
        &cfg,
        &dests,
        &reloaded,
        &[],
        None,
        DataKind::Text,
        Arc::from(b"# Hello Docs".to_vec()),
        "readme.md",
        &interaction,
    );
    assert!(res.is_success, "errors: {:?}", res.errors);
    assert_eq!(res.url, "https://docs.example/uploaded/readme.md");
    let req = recorded.lock().unwrap();
    assert!(req.starts_with("POST /docs HTTP/1.1"), "{req}");
    assert!(req.contains("# Hello Docs"), "{req}");

    // Removing the route works cleanly and returns false on second remove.
    assert!(cli_store.remove_route(".md").unwrap());
    assert!(!cli_store.remove_route("md").unwrap());
    let _ = std::fs::remove_dir_all(&dir);
}

fn s3_cfg_for(endpoint: &str, bucket: &str) -> UploadersConfig {
    let mut cfg = UploadersConfig::default();
    cfg.amazon_s3_settings = AmazonS3Settings {
        access_key_id: Some("AK".into()),
        secret_access_key: Some("S3-SECRET-VALUE".into()),
        endpoint: Some(endpoint.into()),
        region: Some("us-east-1".into()),
        use_path_style: true,
        bucket: Some(bucket.into()),
        ..Default::default()
    };
    cfg
}

fn serve_s3_once() -> (String, Arc<Mutex<String>>, TcpListener) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let recorded = Arc::new(Mutex::new(String::new()));
    let rec = recorded.clone();
    let accept = listener.try_clone().unwrap();
    thread::spawn(move || {
        let Ok((mut stream, _)) = accept.accept() else { return };
        let mut buf = Vec::new();
        let mut tmp = [0u8; 4096];
        while let Ok(n) = stream.read(&mut tmp) {
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&tmp[..n]);
            if let Some(end) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                let head = String::from_utf8_lossy(&buf[..end]).to_ascii_lowercase();
                let length = head
                    .lines()
                    .find_map(|l| l.strip_prefix("content-length:"))
                    .and_then(|v| v.trim().parse::<usize>().ok())
                    .unwrap_or(0);
                if buf.len() >= end + 4 + length {
                    break;
                }
            }
        }
        *rec.lock().unwrap() = String::from_utf8_lossy(&buf).into_owned();
        let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    });
    (format!("http://{addr}"), recorded, listener)
}

#[test]
fn renamed_uploads_route_by_original_name_and_send_pattern_name() {
    let interaction: Arc<dyn Interaction> = Arc::new(NoInteraction);
    let dests = default_dests();
    let store = MemorySecretStore::new();

    // 1. Direct `file_type_overrides`: `.env` renamed to `pattern-name.env` must stay on the
    // default destination (private S3), never hitting the `env` override (public).
    let (private_ep, private_req, _l1) = serve_s3_once();
    let (public_ep, public_req, _l2) = serve_s3_once();
    let mut cfg = s3_cfg_for(&private_ep, "private-bucket");
    cfg.custom_uploaders_list.push(CustomUploaderItem {
        name: "Public Env".into(),
        destination_type: CustomUploaderDestinationType::FileUploader,
        request_url: format!("{public_ep}/public"),
        body: sharex_uploaders::custom::CustomUploaderBody::Binary,
        ..Default::default()
    });
    let public_target = RouteTarget::resolve("Public Env", &cfg).unwrap();
    let mut direct_table = FileTypeRouteTable::default();
    direct_table.set("env", &public_target).unwrap();

    let env_out = upload_routed_for_task_with_secrets_as(
        &Job::default(),
        &cfg,
        &dests,
        &direct_table,
        Some(&store),
        &[],
        &[],
        None,
        DataKind::File,
        Arc::from(b"SECRET=1".to_vec()),
        ".env",
        "pattern-name.env",
        &interaction,
    );
    assert!(env_out.result.is_success, "errors: {:?}", env_out.result.errors);
    let env_res = env_out.resolution.expect("resolved destination");
    assert_eq!(env_res.source, RouteSource::CategoryDefault(DataKind::File));
    assert_eq!(env_res.target, RouteTarget::BuiltIn(UploaderService::File("AmazonS3")));
    let private_line = private_req.lock().unwrap().lines().next().unwrap_or("").to_owned();
    assert!(
        private_line.starts_with("PUT /private-bucket/") && private_line.ends_with("/pattern-name.env HTTP/1.1"),
        "{private_line}"
    );
    assert!(public_req.lock().unwrap().is_empty(), "dotfile must never hit the env override");

    // 2. Custom file types: `.env` renamed to `pattern-name.env` must route to `OtherFiles`, not
    // the custom `EnvFiles` (`["env"]`) route, and `backup.tar.gz` must route to `TarGzArchives`.
    let (private_ep2, private_req2, _l3) = serve_s3_once();
    let (public_ep2, public_req2, _l4) = serve_s3_once();
    let (archive_ep, archive_req, _l5) = serve_s3_once();
    let mut custom_table = FileTypeRouteTable::default();
    let private_inst = custom_table
        .add_instance_from_config(
            "Private Default",
            "AmazonS3",
            &s3_cfg_for(&private_ep2, "private-bucket"),
            None,
            Some(&store),
        )
        .unwrap();
    let public_inst = custom_table
        .add_instance_from_config(
            "Public Env Inst",
            "AmazonS3",
            &s3_cfg_for(&public_ep2, "public-bucket"),
            None,
            Some(&store),
        )
        .unwrap();
    let archive_inst = custom_table
        .add_instance_from_config(
            "Archives Inst",
            "AmazonS3",
            &s3_cfg_for(&archive_ep, "archive-bucket"),
            None,
            Some(&store),
        )
        .unwrap();
    let env_type = custom_table.add_custom_file_type("EnvFiles", &["env"]).unwrap();
    let tgz_type = custom_table.add_custom_file_type("TarGzArchives", &["tar.gz"]).unwrap();
    custom_table
        .set_destination_route(FileTypeRef::Custom(env_type.id), &public_inst.id)
        .unwrap();
    custom_table
        .set_destination_route(FileTypeRef::Custom(tgz_type.id), &archive_inst.id)
        .unwrap();
    custom_table
        .set_destination_route(FileTypeRef::Premade(PremadeFileType::OtherFiles), &private_inst.id)
        .unwrap();

    let custom_env_out = upload_routed_for_task_with_secrets_as(
        &Job::default(),
        &UploadersConfig::default(),
        &dests,
        &custom_table,
        Some(&store),
        &[],
        &[],
        None,
        DataKind::File,
        Arc::from(b"SECRET=2".to_vec()),
        ".env",
        "pattern-name.env",
        &interaction,
    );
    assert!(custom_env_out.result.is_success, "errors: {:?}", custom_env_out.result.errors);
    let custom_env_res = custom_env_out.resolution.expect("resolved destination");
    assert_eq!(custom_env_res.instance_id.as_deref(), Some(private_inst.id.as_str()));
    let private_line2 = private_req2.lock().unwrap().lines().next().unwrap_or("").to_owned();
    assert!(
        private_line2.starts_with("PUT /private-bucket/") && private_line2.ends_with("/pattern-name.env HTTP/1.1"),
        "{private_line2}"
    );
    assert!(public_req2.lock().unwrap().is_empty(), "dotfile must never hit the custom env route");

    let custom_tgz_out = upload_routed_for_task_with_secrets_as(
        &Job::default(),
        &UploadersConfig::default(),
        &dests,
        &custom_table,
        Some(&store),
        &[],
        &[],
        None,
        DataKind::File,
        Arc::from(b"TGZ".to_vec()),
        "backup.tar.gz",
        "pattern-name.tar.gz",
        &interaction,
    );
    assert!(custom_tgz_out.result.is_success, "errors: {:?}", custom_tgz_out.result.errors);
    let custom_tgz_res = custom_tgz_out.resolution.expect("resolved destination");
    assert_eq!(custom_tgz_res.instance_id.as_deref(), Some(archive_inst.id.as_str()));
    let archive_line = archive_req.lock().unwrap().lines().next().unwrap_or("").to_owned();
    assert!(
        archive_line.starts_with("PUT /archive-bucket/") && archive_line.ends_with("/pattern-name.tar.gz HTTP/1.1"),
        "{archive_line}"
    );

    // 3. Direct `file_type_overrides` for `tar.gz` beats `gz` and uploads with `.tar.gz`.
    let (archive_ep2, archive_req2, _l6) = serve_s3_once();
    let mut direct_tgz_table = FileTypeRouteTable::default();
    let archive_inst2 = direct_tgz_table
        .add_instance_from_config(
            "Direct Archives",
            "AmazonS3",
            &s3_cfg_for(&archive_ep2, "archive-bucket"),
            None,
            Some(&store),
        )
        .unwrap();
    let archive_target = RouteTarget::resolve_with_table(&archive_inst2.id, &cfg, &direct_tgz_table).unwrap();
    direct_tgz_table.set("gz", &public_target).unwrap();
    direct_tgz_table.set("tar.gz", &archive_target).unwrap();

    let direct_tgz_out = upload_routed_for_task_with_secrets_as(
        &Job::default(),
        &cfg,
        &dests,
        &direct_tgz_table,
        Some(&store),
        &[],
        &[],
        None,
        DataKind::File,
        Arc::from(b"TGZ2".to_vec()),
        "backup.tar.gz",
        "pattern-name.tar.gz",
        &interaction,
    );
    assert!(direct_tgz_out.result.is_success, "errors: {:?}", direct_tgz_out.result.errors);
    let direct_tgz_res = direct_tgz_out.resolution.expect("resolved destination");
    assert_eq!(direct_tgz_res.source, RouteSource::FileTypeRoute { extension: "tar.gz".into() });
    assert_eq!(direct_tgz_res.instance_id.as_deref(), Some(archive_inst2.id.as_str()));
    let archive_line2 = archive_req2.lock().unwrap().lines().next().unwrap_or("").to_owned();
    assert!(
        archive_line2.starts_with("PUT /archive-bucket/") && archive_line2.ends_with("/pattern-name.tar.gz HTTP/1.1"),
        "{archive_line2}"
    );

    // 4. Picker prompt uses the original route file name when the routed instance is invalid.
    struct RecordingPicker(Arc<Mutex<Option<String>>>);
    impl Interaction for RecordingPicker {
        fn pick_instance(&self, prompt: &InstancePickerPrompt) -> Option<String> {
            *self.0.lock().unwrap() = Some(prompt.file_name.clone());
            None
        }
    }
    let seen_prompt_name = Arc::new(Mutex::new(None));
    let picker: Arc<dyn Interaction> = Arc::new(RecordingPicker(seen_prompt_name.clone()));
    let mut broken_table = FileTypeRouteTable::default();
    let broken_default = broken_table
        .add_instance("Broken Default", "AmazonS3", serde_json::json!({}), None)
        .unwrap();
    broken_table
        .set_destination_route(FileTypeRef::Premade(PremadeFileType::OtherFiles), &broken_default.id)
        .unwrap();
    let picker_out = upload_routed_for_task_with_secrets_as(
        &Job::default(),
        &UploadersConfig::default(),
        &dests,
        &broken_table,
        Some(&store),
        &[],
        &[],
        None,
        DataKind::File,
        Arc::from(b"SECRET=3".to_vec()),
        ".env",
        "pattern-name.env",
        &picker,
    );
    assert!(picker_out.result.is_error());
    assert_eq!(seen_prompt_name.lock().unwrap().as_deref(), Some(".env"));
}
