//! Command-line & single-instance IPC dispatch for the Native Shell (NSH) ShareX app.
//!
//! Handles initial startup arguments (`-silent`, `-RectangleRegion`, `-PrintScreen`,
//! `-ImageEditor [FILE]`, `-Task <name>`, positional file paths) as well as arguments
//! forwarded from subsequent launches via `sharex-ipc`.

use nsh_core::prelude::*;
use sharex_core::HotkeyType;
use std::path::PathBuf;
use std::sync::{mpsc, Mutex};
use std::time::Duration;

use crate::store::AppStore;

/// Startup CLI state handed from `sharex-nsh/src/main.rs` before the UI boots.
pub struct CliStartup {
    pub initial_args: Vec<String>,
    pub silent: bool,
    pub ipc_rx: Option<mpsc::Receiver<Vec<String>>>,
}

static PENDING_STARTUP: Mutex<Option<CliStartup>> = Mutex::new(None);

/// Registers initial CLI args and the `sharex-ipc` receiver before `platform::run_app`.
pub fn set_startup(startup: CliStartup) {
    if let Ok(mut slot) = PENDING_STARTUP.lock() {
        *slot = Some(startup);
    }
}

fn take_startup() -> Option<CliStartup> {
    PENDING_STARTUP.lock().ok().and_then(|mut s| s.take())
}

/// Parsed action from a ShareX CLI argument vector.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CliAction {
    RunJob(HotkeyType),
    RunWorkflow(String),
    OpenImageEditor(Option<PathBuf>),
    ImportCustomUploader(PathBuf),
    UploadFile(PathBuf),
    ShowMainWindow,
}

/// Returns true if the flag is a process-setup flag preserved across restarts.
pub fn is_process_setup_flag(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "p" | "portable" | "sandbox" | "silent" | "s" | "multi" | "m"
    )
}

/// Parses raw CLI arguments (after stripping program name) into actions + silent flag.
pub fn parse_args(args: &[String]) -> (Vec<CliAction>, bool) {
    let mut actions = Vec::new();
    let mut silent = false;
    let mut i = 0;
    while i < args.len() {
        let raw = &args[i];
        if raw.starts_with('-') || (raw.starts_with('/') && !raw[1..].contains('/')) {
            let name = raw.trim_start_matches(['-', '/']);
            let lower = name.to_ascii_lowercase();
            match lower.as_str() {
                "s" | "silent" => {
                    silent = true;
                }
                "p" | "portable" | "sandbox" | "multi" | "m" | "autoclose" => {}
                "region" => actions.push(CliAction::RunJob(HotkeyType::RectangleRegion)),
                "image-editor" | "imageeditor" => {
                    let next_file = args
                        .get(i + 1)
                        .filter(|s| !s.starts_with('-') && (!s.starts_with('/') || s[1..].contains('/')))
                        .map(|s| {
                            i += 1;
                            PathBuf::from(s)
                        });
                    actions.push(CliAction::OpenImageEditor(next_file));
                }
                "task" | "workflow" => {
                    if let Some(target) = args.get(i + 1) {
                        i += 1;
                        actions.push(CliAction::RunWorkflow(target.clone()));
                    }
                }
                "customuploader" => {
                    if let Some(target) = args.get(i + 1) {
                        i += 1;
                        let path = PathBuf::from(target);
                        if crate::store::is_sxcu_path(&path) && path.exists() {
                            actions.push(CliAction::ImportCustomUploader(path));
                        }
                    }
                }
                _ => {
                    if let Some(job) = HotkeyType::from_name(name) {
                        actions.push(CliAction::RunJob(job));
                    }
                }
            }
        } else {
            let path = PathBuf::from(raw);
            if path.exists() {
                if crate::store::is_sxcu_path(&path) {
                    actions.push(CliAction::ImportCustomUploader(path));
                } else {
                    actions.push(CliAction::UploadFile(path));
                }
            }
        }
        i += 1;
    }
    (actions, silent)
}

/// Executes a parsed CLI action against the live `AppStore`.
pub(crate) fn dispatch_action(store: AppStore, action: CliAction) {
    match action {
        CliAction::RunJob(job) => {
            store.run_hotkey_job_with_settings(job, None);
        }
        CliAction::RunWorkflow(name) => {
            let hotkeys = store.hotkeys.get_untracked();
            if let Some(hk) = hotkeys.iter().find(|h| {
                h.task_settings.description.eq_ignore_ascii_case(&name)
                    || format!("{:?}", h.task_settings.job).eq_ignore_ascii_case(&name)
            }) {
                store.run_hotkey_job_with_settings(
                    hk.task_settings.job,
                    Some(hk.task_settings.clone()),
                );
            } else if let Some(job) = HotkeyType::from_name(&name) {
                store.run_hotkey_job_with_settings(job, None);
            } else {
                log::warn!("CLI workflow not found: {name}");
            }
        }
        CliAction::OpenImageEditor(Some(path)) => {
            store.open_editor_from_file(&path);
        }
        CliAction::OpenImageEditor(None) => {
            store.run_hotkey_job_with_settings(HotkeyType::ImageEditor, None);
        }
        CliAction::ImportCustomUploader(path) => {
            store.request_import_custom_uploader(&path);
        }
        CliAction::UploadFile(path) => {
            store.upload_files_batch(vec![path], sharex_core::settings::TaskSettings::default());
        }
        CliAction::ShowMainWindow => {
            let w = nsh_core::element::desktop::main_window();
            w.show();
            w.focus();
        }
    }
}

/// Installs initial CLI dispatch and the `sharex-ipc` listener poller inside the NSH UI runtime.
pub(crate) fn install(store: AppStore) {
    let Some(startup) = take_startup() else {
        return;
    };

    if startup.silent {
        nsh_core::element::desktop::main_window().hide();
    }

    let (initial_actions, _) = parse_args(&startup.initial_args);
    if !initial_actions.is_empty() {
        spawn(async move {
            timer(Duration::from_millis(50)).await;
            for action in initial_actions {
                dispatch_action(store, action);
            }
        });
    }

    if let Some(rx) = startup.ipc_rx {
        spawn(async move {
            loop {
                timer(Duration::from_millis(80)).await;
                let mut disconnected = false;
                loop {
                    match rx.try_recv() {
                        Ok(args) => {
                            let (actions, silent) = parse_args(&args);
                            if actions.is_empty() && !silent {
                                dispatch_action(store, CliAction::ShowMainWindow);
                            } else {
                                for action in actions {
                                    dispatch_action(store, action);
                                }
                            }
                        }
                        Err(mpsc::TryRecvError::Empty) => break,
                        Err(mpsc::TryRecvError::Disconnected) => {
                            disconnected = true;
                            break;
                        }
                    }
                }
                if disconnected {
                    break;
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_args_recognizes_jobs_workflows_silent_and_editor() {
        let args = vec![
            "-silent".to_owned(),
            "-RectangleRegion".to_owned(),
            "-workflow".to_owned(),
            "My Capture".to_owned(),
            "--image-editor".to_owned(),
            "/tmp/test.png".to_owned(),
        ];
        let (actions, silent) = parse_args(&args);
        assert!(silent);
        assert_eq!(
            actions,
            vec![
                CliAction::RunJob(HotkeyType::RectangleRegion),
                CliAction::RunWorkflow("My Capture".to_owned()),
                CliAction::OpenImageEditor(Some(PathBuf::from("/tmp/test.png"))),
            ]
        );
    }

    #[test]
    fn parse_args_maps_region_alias() {
        let (actions, silent) = parse_args(&["--region".to_owned()]);
        assert!(!silent);
        assert_eq!(actions, vec![CliAction::RunJob(HotkeyType::RectangleRegion)]);
    }

    #[test]
    fn parse_args_routes_sxcu_files_to_custom_uploader_import() {
        let dir = std::env::temp_dir().join(format!("sharex-cli-sxcu-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let sxcu = dir.join("demo.sxcu");
        let txt = dir.join("note.txt");
        std::fs::write(&sxcu, "{}").unwrap();
        std::fs::write(&txt, "hi").unwrap();

        let (actions, _) = parse_args(&[
            "-CustomUploader".to_owned(),
            sxcu.to_string_lossy().into_owned(),
            sxcu.to_string_lossy().into_owned(),
            txt.to_string_lossy().into_owned(),
        ]);
        assert_eq!(
            actions,
            vec![
                CliAction::ImportCustomUploader(sxcu.clone()),
                CliAction::ImportCustomUploader(sxcu.clone()),
                CliAction::UploadFile(txt.clone()),
            ]
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sxcu_import_label_strips_bidi_and_formats_host() {
        let mut item = sharex_uploaders::CustomUploaderItem::new();
        item.name = "MyHost".to_owned();
        item.request_url = "https://user:pass@upload.\u{202E}example.com/api".to_owned();
        assert_eq!(
            crate::store::custom_uploader_import_label(&item),
            "MyHost (upload.example.com)"
        );
        let dest_text = crate::store::custom_uploader_destinations_text(
            sharex_uploaders::custom::CustomUploaderDestinationType::ImageUploader
                | sharex_uploaders::custom::CustomUploaderDestinationType::URLShortener,
        );
        assert_eq!(dest_text.as_deref(), Some("images/urls"));
    }
}
