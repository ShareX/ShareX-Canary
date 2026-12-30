//! End-to-end test proving ordinary `log::warn!` events go through the filtered NSH logger
//! into both the live `sharex_core::debug_log` buffer (Debug log window) and the configured log file.

use std::sync::{Arc, Mutex};

struct RecordingConsole {
    lines: Arc<Mutex<Vec<String>>>,
}

impl sharex_nsh_app::ConsoleLog for RecordingConsole {
    fn enabled(&self, metadata: &sharex_nsh_app::log::Metadata) -> bool {
        metadata.level() <= sharex_nsh_app::log::Level::Trace
    }

    fn matches(&self, record: &sharex_nsh_app::log::Record) -> bool {
        self.enabled(record.metadata())
    }

    fn log(&self, record: &sharex_nsh_app::log::Record) {
        self.lines
            .lock()
            .unwrap()
            .push(format!("[{}] {}", record.level(), record.args()));
    }

    fn flush(&self) {}
}

#[test]
fn ordinary_warning_reaches_debug_log_window_subscriber_and_configured_file() {
    let dir = std::env::temp_dir().join(format!(
        "sharex-nsh-debug-log-wiring-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let paths = sharex_core::paths::AppPaths {
        personal_folder: dir.clone(),
        portable: false,
        sandbox: false,
    };
    let expected_log_file = paths
        .log_file()
        .expect("non-sandbox paths must have a log file");
    sharex_nsh_app::configure_debug_log_file(&paths);

    let console_lines = Arc::new(Mutex::new(Vec::new()));
    sharex_nsh_app::install_logger(
        RecordingConsole {
            lines: console_lines.clone(),
        },
        sharex_nsh_app::log::LevelFilter::Trace,
    );

    let received = Arc::new(Mutex::new(String::new()));
    let recv_cb = received.clone();
    let (_, sub_id) = sharex_core::debug_log::get().subscribe(Box::new(move |line| {
        recv_cb.lock().unwrap().push_str(line);
    }));

    // 1. Ordinary warning must reach console, live subscriber (Debug log window), and log file.
    sharex_nsh_app::log::warn!("ordinary warning reaches window and file");
    // 2. suppaftp trace must be dropped.
    sharex_nsh_app::log::trace!(target: "suppaftp::sync_ftp", "PASS leaked-trace-secret");
    // 3. PASS command at info level must be redacted.
    sharex_nsh_app::log::info!(target: "sharex_uploaders::ftp", "OUT: PASS topsecret123");

    // A file in place of a directory makes opening the log fail even as root.
    let blocked = dir.join("blocked");
    std::fs::write(&blocked, b"").unwrap();
    let bad_paths = sharex_core::paths::AppPaths {
        personal_folder: blocked,
        ..paths
    };
    sharex_nsh_app::configure_debug_log_file(&bad_paths);
    assert!(
        received
            .lock()
            .unwrap()
            .contains("cannot write the log file")
    );

    sharex_core::debug_log::get().unsubscribe(sub_id);

    let live = received.lock().unwrap().clone();
    assert!(
        live.contains("ordinary warning reaches window and file"),
        "live debug_log subscriber missed ordinary warning: {live:?}"
    );
    assert!(
        !live.contains("leaked-trace-secret"),
        "suppaftp trace leaked into debug_log: {live:?}"
    );
    assert!(
        live.contains("OUT: PASS ***") && !live.contains("topsecret123"),
        "PASS secret was not redacted in debug_log: {live:?}"
    );

    let file_text = std::fs::read_to_string(&expected_log_file)
        .expect("configured debug log file must exist and be readable");
    assert!(
        file_text.contains("ordinary warning reaches window and file"),
        "configured log file missed ordinary warning: {file_text:?}"
    );
    assert!(!file_text.contains("leaked-trace-secret"));
    assert!(file_text.contains("OUT: PASS ***") && !file_text.contains("topsecret123"));

    let _ = std::fs::remove_dir_all(&dir);
}
