//! Command-line & single-instance IPC dispatch for the Native Shell (NSH) ShareX app.
//!
//! Handles initial startup arguments (`-silent`, `-RectangleRegion`, `-PrintScreen`,
//! `-ImageEditor [FILE]`, `-Task <name>`, positional file paths) as well as arguments
//! forwarded from subsequent launches via `sharex-ipc`.

use nsh_core::prelude::*;
use sharex_core::HotkeyType;
use std::collections::VecDeque;
use std::future::poll_fn;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::task::{Poll, Waker};

use crate::store::AppStore;

#[derive(Default)]
struct IpcQueue {
    pending: VecDeque<Vec<String>>,
    senders: usize,
    waker: Option<Waker>,
}

/// Thread-safe sender half of the single-instance IPC wakeup queue.
pub struct IpcSender(Arc<Mutex<IpcQueue>>);

impl Clone for IpcSender {
    fn clone(&self) -> Self {
        if let Ok(mut q) = self.0.lock() {
            q.senders += 1;
        }
        Self(Arc::clone(&self.0))
    }
}

impl Drop for IpcSender {
    fn drop(&mut self) {
        let waker = self.0.lock().ok().and_then(|mut q| {
            q.senders = q.senders.saturating_sub(1);
            (q.senders == 0).then(|| q.waker.take()).flatten()
        });
        if let Some(waker) = waker {
            waker.wake();
        }
    }
}

impl IpcSender {
    /// Queues forwarded CLI arguments and wakes the UI runtime immediately.
    pub fn send(&self, args: Vec<String>) -> Result<(), &'static str> {
        let waker = {
            let mut q = self.0.lock().map_err(|_| "IPC queue lock poisoned")?;
            q.pending.push_back(args);
            q.waker.take()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
        Ok(())
    }
}

/// Async receiver half consumed inside the NSH UI runtime with zero polling delay.
pub struct IpcReceiver(Arc<Mutex<IpcQueue>>);

impl IpcReceiver {
    pub async fn recv(&self) -> Option<Vec<String>> {
        poll_fn(|cx| {
            let Ok(mut q) = self.0.lock() else {
                return Poll::Ready(None);
            };
            if let Some(args) = q.pending.pop_front() {
                return Poll::Ready(Some(args));
            }
            if q.senders == 0 {
                return Poll::Ready(None);
            }
            q.waker = Some(cx.waker().clone());
            Poll::Pending
        })
        .await
    }
}

/// Creates a waker-backed single-instance IPC channel for `sharex-ipc` -> NSH UI dispatch.
pub fn ipc_channel() -> (IpcSender, IpcReceiver) {
    let shared = Arc::new(Mutex::new(IpcQueue {
        pending: VecDeque::new(),
        senders: 1,
        waker: None,
    }));
    (IpcSender(Arc::clone(&shared)), IpcReceiver(shared))
}

/// Startup CLI state handed from `sharex-nsh/src/main.rs` before the UI boots.
pub struct CliStartup {
    pub initial_args: Vec<String>,
    pub silent: bool,
    pub ipc_rx: Option<IpcReceiver>,
}

static PENDING_STARTUP: Mutex<Option<CliStartup>> = Mutex::new(None);

/// Registers initial CLI args and the `sharex-ipc` receiver before `platform::run_app`.
pub fn set_startup(startup: CliStartup) {
    if let Ok(mut slot) = PENDING_STARTUP.lock() {
        *slot = Some(startup);
    }
}

/// Returns whether the pending launch requested `-silent` without consuming startup state.
pub(crate) fn peek_silent() -> bool {
    PENDING_STARTUP
        .lock()
        .ok()
        .and_then(|slot| slot.as_ref().map(|s| s.silent))
        .unwrap_or(false)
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
    ImportImageEffect(PathBuf),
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
                "imageeffect" | "image-effect" => {
                    if let Some(target) = args.get(i + 1) {
                        i += 1;
                        let path = PathBuf::from(target);
                        if crate::image_effects_browser::is_sxie_path(&path) && path.exists() {
                            actions.push(CliAction::ImportImageEffect(path));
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
                } else if crate::image_effects_browser::is_sxie_path(&path) {
                    actions.push(CliAction::ImportImageEffect(path));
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
        CliAction::ImportImageEffect(path) => {
            store.import_image_effect_file(&path);
        }
        CliAction::UploadFile(path) => {
            store.upload_files_batch(vec![path], store.default_task_settings());
        }
        CliAction::ShowMainWindow => {
            store.show_main_window();
        }
    }
}

/// Installs initial CLI dispatch and the waker-backed `sharex-ipc` listener inside the NSH UI runtime.
pub(crate) fn install(store: AppStore) {
    let Some(startup) = take_startup() else {
        return;
    };

    if store.starts_hidden(startup.silent) {
        store.main_window_open.set(false);
    }

    let (initial_actions, _) = parse_args(&startup.initial_args);
    for action in initial_actions {
        dispatch_action(store, action);
    }

    if let Some(rx) = startup.ipc_rx {
        spawn(async move {
            while let Some(args) = rx.recv().await {
                let (actions, silent) = parse_args(&args);
                if actions.is_empty() && !silent {
                    dispatch_action(store, CliAction::ShowMainWindow);
                } else {
                    for action in actions {
                        dispatch_action(store, action);
                    }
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
    fn a_file_from_the_command_line_uses_the_users_task_settings() {
        use nsh_core::prelude::*;
        use sharex_core::AfterCaptureTasks;

        #[component]
        fn CliUploadProbe() -> impl IntoElement {
            let store = AppStore::with_history(false);
            // The before upload window keeps the task it was given, and sends nothing.
            store.after_capture.set(AfterCaptureTasks::ShowBeforeUploadWindow);
            store.file_dest.set("FTP".into());
            let file = std::env::temp_dir().join(format!("sharex-cli-upload-{}.bin", std::process::id()));
            std::fs::write(&file, [0u8, 1, 2]).unwrap();
            dispatch_action(store, CliAction::UploadFile(file.clone()));
            let session = store.flow.before_upload_slot.get_untracked().expect("the user's after capture tasks apply");
            assert_eq!(session.task.file_destination, "FTP");
            let _ = std::fs::remove_file(file);
            text("cli-upload-ok")
        }

        crate::set_headless_for_tests(true);
        let mut app = nsh_testing::Headless::start(nsh_engine::EngineConfig::new(
            nsh_engine::Root::of::<CliUploadProbe>(),
        ))
        .unwrap();
        app.wait_for("cli-upload-ok").unwrap();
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

    #[test]
    fn ipc_channel_wakes_immediately_and_closes_on_sender_drop() {
        use std::future::Future;
        use std::pin::pin;
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::task::{Context, Wake};

        struct CountingWaker(AtomicUsize);
        impl Wake for CountingWaker {
            fn wake(self: Arc<Self>) {
                self.0.fetch_add(1, Ordering::SeqCst);
            }
        }

        let (tx, rx) = ipc_channel();
        let wakes = Arc::new(CountingWaker(AtomicUsize::new(0)));
        let waker = Waker::from(Arc::clone(&wakes));
        let mut cx = Context::from_waker(&waker);

        let mut fut = pin!(rx.recv());
        assert!(matches!(fut.as_mut().poll(&mut cx), Poll::Pending));
        assert_eq!(wakes.0.load(Ordering::SeqCst), 0);

        tx.send(vec!["-RectangleRegion".to_owned()]).unwrap();
        assert_eq!(wakes.0.load(Ordering::SeqCst), 1);
        assert_eq!(
            fut.as_mut().poll(&mut cx),
            Poll::Ready(Some(vec!["-RectangleRegion".to_owned()]))
        );

        tx.send(vec!["-PrintScreen".to_owned()]).unwrap();
        tx.send(vec!["-ImageEditor".to_owned()]).unwrap();
        let mut f1 = pin!(rx.recv());
        assert_eq!(
            f1.as_mut().poll(&mut cx),
            Poll::Ready(Some(vec!["-PrintScreen".to_owned()]))
        );
        let mut f2 = pin!(rx.recv());
        assert_eq!(
            f2.as_mut().poll(&mut cx),
            Poll::Ready(Some(vec!["-ImageEditor".to_owned()]))
        );

        let mut f3 = pin!(rx.recv());
        assert!(matches!(f3.as_mut().poll(&mut cx), Poll::Pending));
        drop(tx);
        assert_eq!(wakes.0.load(Ordering::SeqCst), 2);
        assert_eq!(f3.as_mut().poll(&mut cx), Poll::Ready(None));
    }

    /// Held by the tests that use the process-wide pending startup.
    static STARTUP_TESTS: Mutex<()> = Mutex::new(());

    #[test]
    fn silent_start_hides_the_main_window_only_with_a_tray_icon() {
        #[component]
        fn SilentProbe() -> impl IntoElement {
            let line = |silent: bool, silent_run: bool, show_tray: bool| {
                let mut store = AppStore::with_history(false);
                store.silent_run = silent_run;
                store.show_tray.set(show_tray);
                set_startup(CliStartup {
                    initial_args: if silent { vec!["-silent".to_owned()] } else { Vec::new() },
                    silent,
                    ipc_rx: None,
                });
                install(store);
                let window = store.main_window_open.get_untracked();
                text(format!("-silent {silent}, SilentRun {silent_run}, tray {show_tray}: window {window}"))
            };
            view()
                .child(line(true, false, true))
                .child(line(true, false, false))
                .child(line(false, true, true))
                .child(line(false, true, false))
                .child(line(false, false, true))
                .child(line(false, false, false))
        }

        let _startup = STARTUP_TESTS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        crate::store_settings::set_headless_for_tests(true);
        let mut app = nsh_testing::Headless::start(nsh_engine::EngineConfig::new(
            nsh_engine::Root::of::<SilentProbe>(),
        ))
        .unwrap();
        app.wait_for("-silent true, SilentRun false, tray true: window false").unwrap();
        app.wait_for("-silent true, SilentRun false, tray false: window true").unwrap();
        app.wait_for("-silent false, SilentRun true, tray true: window false").unwrap();
        app.wait_for("-silent false, SilentRun true, tray false: window true").unwrap();
        app.wait_for("-silent false, SilentRun false, tray true: window true").unwrap();
        app.wait_for("-silent false, SilentRun false, tray false: window true").unwrap();
    }

    #[test]
    fn peek_silent_reflects_pending_startup_without_consuming_it() {
        let _startup = STARTUP_TESTS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        set_startup(CliStartup {
            initial_args: vec!["-silent".to_owned()],
            silent: true,
            ipc_rx: None,
        });
        assert!(peek_silent());
        assert!(peek_silent(), "peek_silent must not consume startup state");
        let taken = take_startup().expect("startup state should remain available");
        assert!(taken.silent);
        assert!(!peek_silent());
    }

    #[test]
    fn parse_args_recognizes_sxie_positional_and_flag() {
        let dir = std::env::temp_dir().join(format!("sharex-cli-sxie-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("Demo.sxie");
        std::fs::write(&file, b"placeholder").unwrap();

        let (actions, _) = parse_args(&[file.to_string_lossy().into_owned()]);
        assert_eq!(actions, vec![CliAction::ImportImageEffect(file.clone())]);

        let (actions_flag, _) = parse_args(&[
            "-ImageEffect".to_owned(),
            file.to_string_lossy().into_owned(),
        ]);
        assert_eq!(actions_flag, vec![CliAction::ImportImageEffect(file)]);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
