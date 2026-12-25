//! Embeds the ShareX icon and version information in the Windows launcher, which the portable zip ships as
//! `sharex.exe`, and has the Windows loader take its imported DLLs from System32 only.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    // The loader takes the DLLs the executable imports from System32 only (`/DEPENDENTLOADFLAG`,
    // `LOAD_LIBRARY_SEARCH_SYSTEM32`), not from its own folder or the PATH. Every DLL it imports is in System32, the
    // Visual C++ runtime included (ShareX does not ship it). MSVC's `link.exe` and `lld-link` (LLVM 18 and later) take
    // the flag; the GNU targets have no such flag.
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
    }
    #[cfg(windows)]
    {
        let icon = "../sharex-nsh-app/assets/ShareX.ico";
        println!("cargo:rerun-if-changed={icon}");
        let mut res = winresource::WindowsResource::new();
        // The same values as `crates/sharex/build.rs`.
        res.set_icon(icon)
            .set("FileDescription", "ShareX Canary")
            .set("ProductName", "ShareX Canary")
            .set("CompanyName", "ShareX Team")
            .set("LegalCopyright", "Copyright (c) 2007-2026 ShareX Team")
            .set("OriginalFilename", "sharex.exe")
            .set("InternalName", "sharex");
        if let Err(e) = res.compile() {
            println!("cargo:warning=the Windows resources could not be compiled: {e}");
        }
    }
}
