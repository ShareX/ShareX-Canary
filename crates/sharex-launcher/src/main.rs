//! The launcher of ShareX: the program the user starts, and the one that starts the right version.
//!
//! There is nothing here but the call of the launcher: the work is in the library, so that the tests may
//! drive it.

#![cfg_attr(windows, windows_subsystem = "windows")]

fn main() {
    // The first thing the launcher does on Windows is to narrow the folders a DLL may be loaded from, before
    // anything else of the system is called.
    sharex_launcher::sys::restrict_dll_search_path();
    #[cfg(windows)]
    sharex_launcher::sys::attach_parent_console();

    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let launcher = match std::env::current_exe() {
        Ok(path) => path,
        Err(error) => {
            eprintln!("sharex-launcher: the path of the launcher is not known: {error}");
            std::process::exit(1);
        }
    };

    let root = sharex_launcher::slot_root(&launcher);
    match sharex_launcher::launch(&root, &launcher, &arguments) {
        Ok(launch) => std::process::exit(launch.code),
        Err(error) => {
            eprintln!("sharex-launcher: {error}");
            std::process::exit(1);
        }
    }
}
