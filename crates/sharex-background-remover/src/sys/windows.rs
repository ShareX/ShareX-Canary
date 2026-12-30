//! DirectML (`CreateDirectMLSession`) on the hardware adapter with the most dedicated video memory
//! (`FindPreferredDirectMLAdapter`), with the C# session options: no memory pattern, sequential execution.

use std::path::Path;
use std::sync::OnceLock;

use ort::ep::DirectML;
use ort::session::Session;
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, IDXGIFactory1,
};

struct Adapter {
    device_id: i32,
    name: String,
}

pub(crate) fn gpu_session(
    environment: &ort::environment::Environment,
    path: &Path,
) -> anyhow::Result<(Session, String)> {
    let adapter = preferred_adapter();
    // A builder error holds the builder, which is not `Send`; its message is what matters.
    let message = |e: ort::Error<ort::session::builder::SessionBuilder>| anyhow::anyhow!("{e}");
    let session = Session::builder(environment)?
        .with_memory_pattern(false)
        .map_err(message)?
        .with_parallel_execution(false)
        .map_err(message)?
        .with_execution_providers([DirectML::default()
            .with_device_id(adapter.device_id)
            .build()
            .error_on_failure()])
        .map_err(message)?
        .commit_from_file(path)?;
    Ok((session, adapter.name.clone()))
}

/// Found once per process, as `Lazy<DirectMLAdapter>`; adapter 0 when DXGI can't say.
fn preferred_adapter() -> &'static Adapter {
    static ADAPTER: OnceLock<Adapter> = OnceLock::new();
    ADAPTER.get_or_init(|| {
        find_adapter().unwrap_or(Adapter {
            device_id: 0,
            name: "GPU 0".to_owned(),
        })
    })
}

fn find_adapter() -> Option<Adapter> {
    // SAFETY: plain DXGI enumeration; every returned interface is owned and released by its wrapper.
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1().ok()?;
        let mut best: Option<(Adapter, usize)> = None;
        let mut index = 0u32;
        while let Ok(adapter) = factory.EnumAdapters1(index) {
            if let Ok(desc) = adapter.GetDesc1()
                && desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 == 0
            {
                let memory = desc.DedicatedVideoMemory;
                if best.as_ref().is_none_or(|(_, m)| memory > *m) {
                    let len = desc
                        .Description
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(desc.Description.len());
                    let name = String::from_utf16_lossy(&desc.Description[..len]);
                    best = Some((
                        Adapter {
                            device_id: index as i32,
                            name,
                        },
                        memory,
                    ));
                }
            }
            index += 1;
        }
        best.map(|(adapter, _)| adapter)
    }
}
