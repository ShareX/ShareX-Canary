//! ShareX-Canary standalone desktop binary powered by Native Shell (NSH).

#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

#[cfg(target_os = "linux")]
use nsh_platform_linux as platform;
#[cfg(target_os = "macos")]
use nsh_platform_macos as platform;
#[cfg(target_os = "windows")]
use nsh_platform_windows as platform;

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

    let mut builder =
        env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info"));
    // suppaftp logs every control line at trace, `PASS <password>` included: its logs never go
    // below info, whatever RUST_LOG says.
    builder.filter_module("suppaftp", sharex_nsh_app::log::LevelFilter::Info);
    let console = builder.build();
    let max_level = console.filter();
    sharex_nsh_app::install_logger(EnvConsole(console), max_level);
}

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
fn main() -> impl std::process::Termination {
    init_logger();
    platform::run_app(
        platform::AppSource::Rust(platform::Root::of::<sharex_nsh_app::App>()),
        platform::AppOptions {
            title: "ShareX Canary (NSH)".to_owned(),
            #[cfg(any(target_os = "linux", target_os = "windows"))]
            app_id: "com.getsharex.ShareX.Canary".to_owned(),
            size: (960, 620),
            ..Default::default()
        },
    )
}

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
compile_error!("Run sharex-nsh on macOS, Windows or Linux.");
