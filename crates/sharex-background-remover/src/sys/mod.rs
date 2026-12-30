//! The GPU device: DirectML on Windows; elsewhere there is none (the C# app's DirectML package is Windows only), so Auto
//! runs on the CPU.

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub(crate) use windows::gpu_session;

#[cfg(not(windows))]
pub(crate) fn gpu_session(
    _environment: &ort::environment::Environment,
    _path: &std::path::Path,
) -> anyhow::Result<(ort::session::Session, String)> {
    anyhow::bail!("DirectML is not available on this system.")
}
