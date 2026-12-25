//! ShareX-Canary standalone desktop binary powered by Native Shell (NSH).
//!
//! Supports full ShareX CLI routing (`--help`, `--version`, `--diagnose`, `instance`,
//! `route`, `upload`), `-restart-after <pid>`, and single-instance forwarding via `sharex-ipc`.

#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod cli_ringtone;
mod cli_routes;

use sharex_ipc::{self as single_instance, sys};
use std::sync::Arc;

#[cfg(target_os = "linux")]
use nsh_platform_linux as platform;
#[cfg(target_os = "macos")]
use nsh_platform_macos as platform;
#[cfg(target_os = "windows")]
use nsh_platform_windows as platform;

const RESTART_AFTER: &str = "restart-after";

const HELP_HEAD: &str = "ShareX: screen capture, file sharing and productivity tool.

Usage:
  sharex [-portable|-p] [-sandbox] [-silent] [-<Job>]
  sharex -ImageEditor [FILE]
  sharex --image-editor [FILE]
  sharex --diagnose [--export-profile]
  sharex <command> [args...]

Options:
  -portable, -p        Keep all data next to the executable
  -sandbox             Do not write settings or data files
  -silent, -s          Start without showing the main window
  -multi, -m           Allow multiple instances
  -<Job>               Run a job (for example -RectangleRegion, -PrintScreen)
  -Task <name>         Run a named hotkey workflow
  -ImageEditor [FILE]  Open the Image Editor
  --diagnose           Print the session profile and capture backend plan
  --export-profile     With --diagnose, print a desktop profile as JSON
  -h, --help, help     Print this help and exit
  -V, --version        Print the version and exit

Commands:
";

pub(crate) fn is_leading_start_option(arg: &str) -> bool {
    let Some(name) = arg
        .strip_prefix("--")
        .or_else(|| arg.strip_prefix('-'))
        .or_else(|| arg.strip_prefix('/'))
    else {
        return false;
    };
    name.eq_ignore_ascii_case("portable")
        || name.eq_ignore_ascii_case("p")
        || name.eq_ignore_ascii_case("sandbox")
        || name.eq_ignore_ascii_case("silent")
        || name.eq_ignore_ascii_case("s")
        || name.eq_ignore_ascii_case("multi")
        || name.eq_ignore_ascii_case("m")
}

fn is_help_request(arg: &str) -> bool {
    matches!(
        arg,
        "--help" | "-help" | "-h" | "-?" | "/?" | "/h" | "/help" | "help"
    )
}

fn is_version_request(arg: &str) -> bool {
    matches!(arg, "--version" | "-version" | "-V" | "/version")
}

fn is_restart_after(arg: &str) -> bool {
    (arg.starts_with('-') || arg.starts_with('/'))
        && arg
            .trim_start_matches(['-', '/'])
            .eq_ignore_ascii_case(RESTART_AFTER)
}

fn take_restart_after(args: Vec<String>) -> (Vec<String>, Option<u32>) {
    let mut out = Vec::with_capacity(args.len());
    let mut pid = None;
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        if is_restart_after(&arg) {
            pid = iter.next().and_then(|p| p.parse().ok());
        } else {
            out.push(arg);
        }
    }
    (out, pid)
}

fn wants_multi_instance(args: &[String]) -> bool {
    args.iter().any(|a| {
        (a.starts_with('-') || a.starts_with('/'))
            && matches!(
                a.trim_start_matches(['-', '/'])
                    .to_ascii_lowercase()
                    .as_str(),
                "multi" | "m"
            )
    })
}

fn check_early_exit(args: &[String]) -> Option<i32> {
    let idx = args.iter().position(|a| !is_leading_start_option(a))?;
    let rest = &args[idx..];
    let first = rest[0].as_str();
    if is_help_request(first)
        || (matches!(first, "instance" | "route" | "upload")
            && rest.get(1).is_some_and(|next| is_help_request(next)))
    {
        println!("{HELP_HEAD}{}\n  {}", cli_routes::usage_text(), cli_ringtone::USAGE.lines().next().unwrap_or_default());
        return Some(0);
    }
    if is_version_request(first) {
        println!("sharex {}", env!("CARGO_PKG_VERSION"));
        return Some(0);
    }
    None
}

fn try_diagnose(args: &[String]) -> bool {
    let diagnose = args.iter().any(|a| a == "--diagnose");
    if !diagnose {
        return false;
    }
    let export_profile = args.iter().any(|a| a == "--export-profile");
    if export_profile {
        let doc = serde_json::json!({
            "environment": sharex_session::Environment::from_process(),
            "expect": {},
        });
        match serde_json::to_string_pretty(&doc) {
            Ok(json) => println!("{json}"),
            Err(e) => eprintln!("failed to serialize session profile: {e}"),
        }
    } else {
        let profile = sharex_session::SessionProfile::detect();
        let plan = sharex_session::plan(&profile, &sharex_session::Overrides::from_process());
        println!("Session profile: {profile:#?}");
        println!("Backend plan: {plan:#?}");
    }
    true
}

/// The log filter without a `RUST_LOG`: information and up, but only warnings and errors from the Linux desktop crates,
/// which log every D-Bus call and every capture step at info (matching GPUI `crates/sharex/src/main.rs`). `tracing`
/// gives a span without fields the target `tracing::span` in place of its crate. `RUST_LOG=info` shows them all again.
#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
const DEFAULT_LOG_FILTER: &str = "info,zbus=warn,libwayshot_xcap=warn,tracing::span=warn";

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
fn init_logger() {
    struct EnvConsole(env_logger::Logger);

    impl sharex_nsh_app::ConsoleLog for EnvConsole {
        fn enabled(&self, metadata: &sharex_nsh_app::log::Metadata) -> bool {
            sharex_nsh_app::log::Log::enabled(&self.0, metadata)
        }

        fn matches(&self, record: &sharex_nsh_app::log::Record) -> bool {
            self.0.matches(record)
        }

        fn log(&self, record: &sharex_nsh_app::log::Record) {
            sharex_nsh_app::log::Log::log(&self.0, record);
        }

        fn flush(&self) {
            sharex_nsh_app::log::Log::flush(&self.0);
        }
    }

    let mut builder = env_logger::Builder::from_env(
        env_logger::Env::default().default_filter_or(DEFAULT_LOG_FILTER),
    );
    // suppaftp logs every control line at trace, `PASS <password>` included: its logs never go
    // below info, whatever RUST_LOG says.
    builder.filter_module("suppaftp", sharex_nsh_app::log::LevelFilter::Info);
    let console = builder.build();
    let max_level = console.filter();
    sharex_nsh_app::install_logger(EnvConsole(console), max_level);
}

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
fn main() -> impl std::process::Termination {
    sharex_core::sys::restrict_dll_search_path();
    sharex_capture::profile::process_started();
    sharex_core::debug_log::log_panics();

    let (raw_args, restart_after) = take_restart_after(std::env::args().skip(1).collect());
    if let Some(pid) = restart_after {
        sys::wait_for_exit(pid, std::time::Duration::from_secs(10));
    }
    attach_parent_console();
    if let Some(code) = check_early_exit(&raw_args) {
        std::process::exit(code);
    }
    if try_diagnose(&raw_args) {
        std::process::exit(0);
    }
    let extra_ext_dir = sharex_core::paths::default_personal_folder()
        .join("extensions")
        .join("destinations");
    let _destination_extensions =
        match sharex_destination_extensions::DestinationExtensionRuntime::start_default(Some(&extra_ext_dir)) {
            Ok(rt) => {
                rt.install_global();
                Some(rt)
            }
            Err(e) => {
                eprintln!("warning: destination extension runtime failed to start: {e}");
                None
            }
        };
    if let Some(code) = cli_ringtone::try_run(&raw_args).or_else(|| cli_routes::try_run(&raw_args)) {
        std::process::exit(code);
    }

    init_logger();

    // Single-instance lock & argument forwarding via `sharex-ipc`.
    sys::hold_app_mutex();
    let detected = sharex_core::AppPaths::detect_startup(&raw_args);
    let mut ipc_rx = None;
    let mut _socket_cleanup = None;
    if !wants_multi_instance(&raw_args) {
        match single_instance::location_for(&detected.paths.personal_folder, detected.paths.sandbox)
        {
            Ok(loc) => {
                let cwd = std::env::current_dir().unwrap_or_default();
                let forward_args = single_instance::absolutize_paths(
                    &single_instance::strip_location_flags(&raw_args),
                    &cwd,
                );
                let token = single_instance::activation_token_from_env(
                    std::env::var_os("XDG_ACTIVATION_TOKEN"),
                );
                match single_instance::acquire(&loc, &forward_args, token.as_deref()) {
                    Ok(single_instance::Outcome::First(listener)) => {
                        _socket_cleanup = Some(listener.cleanup());
                        let (tx, rx) = sharex_nsh_app::cli_dispatch::ipc_channel();
                        single_instance::serve(
                            listener,
                            Arc::new(move |req| {
                                tx.send(req.args)
                                    .map_err(|_| "ShareX UI is shutting down".to_owned())
                            }),
                        );
                        ipc_rx = Some(rx);
                    }
                    Ok(single_instance::Outcome::Forwarded) => {
                        std::process::exit(0);
                    }
                    Err(single_instance::Error::Unavailable(reason)) => {
                        sharex_nsh_app::log::warn!("single-instance IPC unavailable: {reason}");
                    }
                    Err(single_instance::Error::Failed(reason)) => {
                        eprintln!("{reason}");
                        std::process::exit(1);
                    }
                }
            }
            Err(err) => {
                sharex_nsh_app::log::warn!("single-instance location unavailable: {err}")
            }
        }
    }

    let (_, silent) = sharex_nsh_app::cli_dispatch::parse_args(&raw_args);
    sharex_nsh_app::cli_dispatch::set_startup(sharex_nsh_app::cli_dispatch::CliStartup {
        initial_args: raw_args,
        silent,
        ipc_rx,
    });

    platform::run_app(
        platform::AppSource::Rust(sharex_nsh_app::root()),
        platform::AppOptions {
            title: "ShareX Canary".to_owned(),
            #[cfg(any(target_os = "linux", target_os = "windows"))]
            app_id: "com.getsharex.ShareX.Canary".to_owned(),
            size: (960, 620),
            ..Default::default()
        },
    )
}

#[cfg(target_os = "windows")]
fn attach_parent_console() {
    unsafe extern "system" {
        fn AttachConsole(process_id: u32) -> i32;
    }
    const ATTACH_PARENT_PROCESS: u32 = u32::MAX;
    unsafe {
        AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

#[cfg(not(target_os = "windows"))]
fn attach_parent_console() {}

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
compile_error!("Run sharex on macOS, Windows or Linux.");
