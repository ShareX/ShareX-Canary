//! Puts the browser manifests (`host-manifest-chrome.json`, `host-manifest-firefox.json`) next to the Windows
//! executables, where the C# app ships them: the Integration page registers their paths, and their `path` names this
//! host relative to their own folder. Packaging (zip, installer) takes them from there with the executables. It also
//! has the Windows loader take the host's imported DLLs from System32 only.

include!("../profile_dirs.rs");

fn main() {
    const MANIFESTS: [&str; 2] = ["host-manifest-chrome.json", "host-manifest-firefox.json"];
    // The loader takes the DLLs the executable imports from System32 only (`/DEPENDENTLOADFLAG`,
    // `LOAD_LIBRARY_SEARCH_SYSTEM32`), not from its own folder or the PATH. Every DLL it imports is in System32, the
    // Visual C++ runtime included (ShareX does not ship it). MSVC's `link.exe` and `lld-link` (LLVM 18 and later) take
    // the flag; the GNU targets have no such flag.
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
    }
    for name in MANIFESTS {
        println!("cargo:rerun-if-changed=assets/{name}");
    }
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    for profile_dir in profile_dirs() {
        for name in MANIFESTS {
            // Copied again when the copy is deleted.
            println!(
                "cargo:rerun-if-changed={}",
                profile_dir.join(name).display()
            );
            if let Err(e) = std::fs::copy(format!("assets/{name}"), profile_dir.join(name)) {
                println!("cargo:warning={name} could not be copied next to the executable: {e}");
            }
        }
    }
}
