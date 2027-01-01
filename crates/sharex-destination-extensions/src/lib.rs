//! NSH 0.11 Destination Extension host runtime for ShareX-Canary.
//!
//! Runs a headless [`nsh_engine::Engine`] with QuickJS enabled (`App::Js`) that activates
//! ShareX Destination extensions through NSH 0.11's `nsh/extensions` (`Extensions.activate`),
//! exposes native streaming HTTP + registry primitives via `#[native_module("sharex/destinations")]`,
//! and installs itself as [`sharex_uploaders::extensions::ExtensionDestinationDispatcher`].

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, RwLock};
use std::time::Duration;

use nsh_core::prelude::*;
use nsh_core::{ApproxTextEngine, MountBatch, Size, geometry::px};
use nsh_engine::{AppError, Bundle, BundleCode, Engine, EngineConfig, LaunchedExtension, MountSink};
use serde::{Deserialize, Serialize};
use sharex_uploaders::extensions::{
    ExtensionDestinationDispatcher, ExtensionProviderMetadata, ExtensionUploadRequest,
};
use sharex_uploaders::http::{self, Body, Job, Method, Multipart, ProxySettings};
use sharex_uploaders::result::UploadResult;
use tokio::sync::{mpsc, oneshot};

/// Embedded host bootstrap ES module that bridges `nsh/extensions` to `sharex/destinations`.
const HOST_BOOTSTRAP_JS: &str = include_str!("host_bootstrap.js");

/// Built-in first-party NSH destination extensions shipped with ShareX-Canary.
const BUNDLED_UGUU_JS: &str = include_str!("../../../extensions/destinations/uguu/index.js");
const BUNDLED_HASTEBIN_JS: &str = include_str!("../../../extensions/destinations/hastebin/index.js");
const BUNDLED_KOVAFORGE_JS: &str = include_str!("../../../extensions/destinations/kovaforge/index.js");

/// Maximum byte size for populating `ctx.file.textContent` for text uploaders (1 MiB).
const MAX_TEXT_INLINE_BYTES: usize = 1024 * 1024;

/// Activation status reported by NSH's `Extensions.activate(hostApi)`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtensionActivationReport {
    pub id: String,
    #[serde(default)]
    pub version: Option<String>,
    pub ok: bool,
    #[serde(default)]
    pub error: Option<String>,
}

/// Reads the proxy the settings name now. The app and `sharexcli` give the runtime one, so that a request an
/// extension makes on its own, without an upload's job, still goes through the user's proxy.
type ProxyReader = Box<dyn Fn() -> Option<ProxySettings> + Send + Sync>;

struct ActiveFileHandle {
    data: Arc<[u8]>,
    file_name: String,
    mime_type: String,
    job: Job,
}

struct HostState {
    proxy: ProxyReader,
    providers: RwLock<HashMap<String, ExtensionProviderMetadata>>,
    activations: RwLock<Vec<ExtensionActivationReport>>,
    pending_calls: Mutex<HashMap<u64, oneshot::Sender<UploadResult>>>,
    file_handles: Mutex<HashMap<String, ActiveFileHandle>>,
    call_tx: Mutex<Option<mpsc::UnboundedSender<String>>>,
    call_rx: Mutex<Option<mpsc::UnboundedReceiver<String>>>,
    next_id: AtomicU64,
    ready: Mutex<bool>,
    ready_cv: Condvar,
}

impl HostState {
    fn new(proxy: ProxyReader) -> Self {
        let (tx, rx) = mpsc::unbounded_channel();
        Self {
            proxy,
            providers: RwLock::new(HashMap::new()),
            activations: RwLock::new(Vec::new()),
            pending_calls: Mutex::new(HashMap::new()),
            file_handles: Mutex::new(HashMap::new()),
            call_tx: Mutex::new(Some(tx)),
            call_rx: Mutex::new(Some(rx)),
            next_id: AtomicU64::new(1),
            ready: Mutex::new(false),
            ready_cv: Condvar::new(),
        }
    }

    fn mark_ready(&self) {
        if let Ok(mut guard) = self.ready.lock() {
            *guard = true;
            self.ready_cv.notify_all();
        }
    }

    fn wait_ready(&self, timeout: Duration) -> bool {
        let Ok(guard) = self.ready.lock() else {
            return false;
        };
        if *guard {
            return true;
        }
        let (guard, _) = self.ready_cv.wait_timeout_while(guard, timeout, |r| !*r).unwrap_or_else(|e| e.into_inner());
        *guard
    }
}

static ACTIVE_HOST: RwLock<Option<Arc<HostState>>> = RwLock::new(None);

fn active_host() -> Option<Arc<HostState>> {
    ACTIVE_HOST.read().ok().and_then(|g| g.clone())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct HttpUploadOptions {
    url: String,
    #[serde(default)]
    method: Option<String>,
    #[serde(default)]
    headers: HashMap<String, String>,
    #[serde(default)]
    multipart_field: Option<String>,
    #[serde(default)]
    form_fields: HashMap<String, String>,
    file_handle_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct HttpRequestOptions {
    url: String,
    #[serde(default)]
    method: Option<String>,
    #[serde(default)]
    headers: HashMap<String, String>,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    content_type: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct HttpResponsePayload {
    status: u16,
    body: String,
    headers: HashMap<String, String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct JsUploadOutcome {
    ok: bool,
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    thumbnail_url: Option<String>,
    #[serde(default)]
    deletion_url: Option<String>,
    #[serde(default)]
    shortened_url: Option<String>,
    #[serde(default)]
    response: Option<String>,
    #[serde(default)]
    error: Option<String>,
}

fn parse_method(raw: Option<&str>, default: Method) -> Method {
    match raw.map(|s| s.to_ascii_uppercase()).as_deref() {
        Some("GET") => Method::Get,
        Some("POST") => Method::Post,
        Some("PUT") => Method::Put,
        Some("PATCH") => Method::Patch,
        Some("DELETE") => Method::Delete,
        _ => default,
    }
}

/// Native module exposed to NSH 0.11 destination extensions via `import { DestinationHost } from "sharex/destinations"`.
#[module]
pub struct DestinationHost;

#[module]
impl DestinationHost {
    /// Registers a destination provider's metadata JSON from an extension's `activate(host)`.
    pub fn register(spec_json: String) {
        let Some(host) = active_host() else {
            return;
        };
        match serde_json::from_str::<ExtensionProviderMetadata>(&spec_json) {
            Ok(meta) => {
                if let Ok(mut map) = host.providers.write() {
                    map.insert(meta.id.clone(), meta);
                }
            }
            Err(e) => log::warn!("sharex-destination-extensions: invalid provider metadata: {e}"),
        }
    }

    /// Unregisters a destination provider when its extension disposer runs.
    pub fn unregister(provider_id: String) {
        if let Some(host) = active_host()
            && let Ok(mut map) = host.providers.write()
        {
            map.remove(&provider_id);
        }
    }

    /// Records the results returned by `Extensions.activate(hostApi)`.
    pub fn report_activations(results_json: String) {
        let Some(host) = active_host() else {
            return;
        };
        if let Ok(list) = serde_json::from_str::<Vec<ExtensionActivationReport>>(&results_json)
            && let Ok(mut guard) = host.activations.write()
        {
            *guard = list;
        }
    }

    /// Signals that initial extension activation has completed.
    pub fn ready() {
        if let Some(host) = active_host() {
            host.mark_ready();
        }
    }

    /// Waits for the next upload RPC call queued from Rust, or returns `None` when shutting down.
    pub async fn next_upload_call() -> Option<String> {
        let host = active_host()?;
        let mut rx = host.call_rx.lock().ok()?.take()?;
        let msg = rx.recv().await;
        if let Ok(mut slot) = host.call_rx.lock() {
            *slot = Some(rx);
        }
        msg
    }

    /// Resolves a pending Rust upload call with the extension's JSON outcome.
    pub fn complete_upload(call_id: f64, outcome_json: String) {
        let id = call_id as u64;
        let Some(host) = active_host() else {
            return;
        };
        let sender = host
            .pending_calls
            .lock()
            .ok()
            .and_then(|mut map| map.remove(&id));
        let Some(tx) = sender else {
            return;
        };
        let result = match serde_json::from_str::<JsUploadOutcome>(&outcome_json) {
            Ok(o) => {
                let mut res = UploadResult::default();
                res.is_success = o.ok;
                if let Some(u) = o.url {
                    res.url = u;
                }
                if let Some(t) = o.thumbnail_url {
                    res.thumbnail_url = t;
                }
                if let Some(d) = o.deletion_url {
                    res.deletion_url = d;
                }
                if let Some(s) = o.shortened_url {
                    res.shortened_url = s;
                }
                if let Some(r) = o.response {
                    res.response = r;
                }
                if let Some(e) = o.error
                    && !e.is_empty()
                {
                    res.errors.push(e);
                }
                res
            }
            Err(e) => UploadResult::error(format!("Invalid extension upload outcome: {e}")),
        };
        let _ = tx.send(result);
    }

    /// Streams an active Rust file handle over HTTP using ShareX's native `sharex_uploaders::http` stack.
    pub async fn http_upload_file(req_json: String) -> Result<String, String> {
        let req: HttpUploadOptions =
            serde_json::from_str(&req_json).map_err(|e| format!("Invalid uploadFile options: {e}"))?;
        let host = active_host().ok_or_else(|| "Destination host is not active".to_string())?;
        let handle = {
            let guard = host
                .file_handles
                .lock()
                .map_err(|_| "File handle lock poisoned".to_string())?;
            let h = guard
                .get(&req.file_handle_id)
                .ok_or_else(|| format!("Unknown file handle '{}'", req.file_handle_id))?;
            (h.data.clone(), h.file_name.clone(), h.mime_type.clone(), h.job.clone())
        };

        blocking(move || {
            let (data, file_name, mime_type, job) = handle;
            let method = parse_method(req.method.as_deref(), Method::Post);
            let headers: Vec<(String, String)> = req.headers.into_iter().collect();
            let body = if let Some(field) = req.multipart_field {
                let fields: Vec<(String, String)> = req.form_fields.into_iter().collect();
                Body::Multipart(Multipart::new(fields).file(&field, &file_name, data))
            } else {
                Body::Stream {
                    data,
                    content_type: Some(mime_type),
                }
            };
            let mut errors = Vec::new();
            let Some(resp) = http::request(&job, &mut errors, method, &req.url, &headers, body) else {
                return Err(if errors.is_empty() {
                    "HTTP upload failed".to_string()
                } else {
                    errors.join("; ")
                });
            };
            let resp_headers: HashMap<String, String> = resp.headers.into_iter().collect();
            let payload = HttpResponsePayload {
                status: resp.status,
                body: resp.text,
                headers: resp_headers,
            };
            serde_json::to_string(&payload).map_err(|e| e.to_string())
        })
        .await
        .map_err(|e| format!("Upload worker panicked: {e}"))?
    }

    /// Executes an HTTP request (JSON/text) using ShareX's native `sharex_uploaders::http` stack.
    pub async fn http_request(req_json: String) -> Result<String, String> {
        let req: HttpRequestOptions =
            serde_json::from_str(&req_json).map_err(|e| format!("Invalid request options: {e}"))?;
        let host = active_host().ok_or_else(|| "Destination host is not active".to_string())?;
        blocking(move || {
            let job = Job { proxy: (host.proxy)(), ..Default::default() };
            let method = parse_method(req.method.as_deref(), Method::Get);
            let headers: Vec<(String, String)> = req.headers.into_iter().collect();
            let body = match req.body {
                Some(text) => Body::Bytes(
                    text.into_bytes(),
                    Some(
                        req.content_type
                            .unwrap_or_else(|| "text/plain; charset=utf-8".to_string()),
                    ),
                ),
                None => Body::None,
            };
            let mut errors = Vec::new();
            let Some(resp) = http::request(&job, &mut errors, method, &req.url, &headers, body) else {
                return Err(if errors.is_empty() {
                    "HTTP request failed".to_string()
                } else {
                    errors.join("; ")
                });
            };
            let resp_headers: HashMap<String, String> = resp.headers.into_iter().collect();
            let payload = HttpResponsePayload {
                status: resp.status,
                body: resp.text,
                headers: resp_headers,
            };
            serde_json::to_string(&payload).map_err(|e| e.to_string())
        })
        .await
        .map_err(|e| format!("HTTP worker panicked: {e}"))?
    }
}

/// NSH native module registry exposing `sharex/destinations`.
#[native_module("sharex/destinations")]
fn native(registry: &mut Registry) {
    registry.module::<DestinationHost>();
}

struct LoggingSink;

impl MountSink for LoggingSink {
    fn submit(&self, _batch: MountBatch) {}

    fn report(&self, error: &AppError) {
        log::warn!(
            "sharex-destination-extensions [{}]: {}",
            error.extension.as_deref().unwrap_or("host"),
            error.message
        );
    }
}

/// Returns the built-in first-party destination extensions shipped with ShareX-Canary.
pub fn bundled_extensions() -> Vec<LaunchedExtension> {
    let mut uguu = LaunchedExtension::default();
    uguu.id = "com.getsharex.dest.uguu".to_owned();
    uguu.version = "1.0.0".to_owned();
    uguu.build = 1;
    uguu.api = nsh_engine::package::ApiVersion::new(1, 0);
    uguu.code = BundleCode::Source(BUNDLED_UGUU_JS.to_owned());

    let mut hastebin = LaunchedExtension::default();
    hastebin.id = "com.getsharex.dest.hastebin".to_owned();
    hastebin.version = "1.0.0".to_owned();
    hastebin.build = 1;
    hastebin.api = nsh_engine::package::ApiVersion::new(1, 0);
    hastebin.code = BundleCode::Source(BUNDLED_HASTEBIN_JS.to_owned());

    let mut kovaforge = LaunchedExtension::default();
    kovaforge.id = "com.getsharex.dest.kovaforge".to_owned();
    kovaforge.version = "1.0.0".to_owned();
    kovaforge.build = 1;
    kovaforge.api = nsh_engine::package::ApiVersion::new(1, 0);
    kovaforge.code = BundleCode::Source(BUNDLED_KOVAFORGE_JS.to_owned());

    vec![uguu, hastebin, kovaforge]
}

/// Discovers unpacked directory extensions (`<dir>/<ext>/nsh.json` + entry JS) for local dev/testing.
pub fn discover_unpacked_extensions(dir: &Path) -> Vec<LaunchedExtension> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return out;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let manifest_path = path.join("nsh.json");
        let Ok(raw_manifest) = std::fs::read_to_string(&manifest_path) else {
            continue;
        };
        let Ok(manifest) = serde_json::from_str::<serde_json::Value>(&raw_manifest) else {
            continue;
        };
        let Some(id) = manifest.get("id").and_then(|v| v.as_str()) else {
            continue;
        };
        let entry_rel = manifest.get("entry").and_then(|v| v.as_str()).unwrap_or("index.js");
        let Ok(source) = std::fs::read_to_string(path.join(entry_rel)) else {
            continue;
        };
        let mut ext = LaunchedExtension::default();
        ext.id = id.to_owned();
        ext.version = manifest
            .get("version")
            .and_then(|v| v.as_str())
            .unwrap_or("0.1.0")
            .to_owned();
        ext.build = manifest.get("build").and_then(|v| v.as_u64()).unwrap_or(1);
        ext.api = nsh_engine::package::ApiVersion::new(1, 0);
        ext.code = BundleCode::Source(source);
        out.push(ext);
    }
    out
}

/// Running NSH 0.11 Destination Extension host.
pub struct DestinationExtensionRuntime {
    _engine: Engine,
    host: Arc<HostState>,
}

impl DestinationExtensionRuntime {
    /// Starts the runtime with bundled first-party extensions plus any unpacked extensions in `extra_dir`.
    /// `proxy` is asked on each request that has no upload of its own.
    pub fn start_default(
        extra_dir: Option<&Path>,
        proxy: impl Fn() -> Option<ProxySettings> + Send + Sync + 'static,
    ) -> Result<Arc<Self>, String> {
        let mut exts = bundled_extensions();
        if let Some(dir) = extra_dir {
            for extra in discover_unpacked_extensions(dir) {
                if !exts.iter().any(|e| e.id == extra.id) {
                    exts.push(extra);
                }
            }
        }
        Self::start_with_extensions(exts, proxy)
    }

    /// Starts the headless NSH 0.11 engine with the given extensions and waits for `Extensions.activate`.
    pub fn start_with_extensions(
        extensions: Vec<LaunchedExtension>,
        proxy: impl Fn() -> Option<ProxySettings> + Send + Sync + 'static,
    ) -> Result<Arc<Self>, String> {
        let host = Arc::new(HostState::new(Box::new(proxy)));
        if let Ok(mut guard) = ACTIVE_HOST.write() {
            *guard = Some(host.clone());
        }

        let bundle = Bundle::source(HOST_BOOTSTRAP_JS.to_owned()).with_extensions(extensions);
        let config = EngineConfig {
            app: nsh_engine::App::Js(bundle),
            viewport: Size::new(px(1.0), px(1.0)),
            trace: false,
            content_culling: false,
            network: None,
            websocket: None,
            refuse_connections: None,
            filesystem: None,
            assets: None,
            environment: Default::default(),
            header_heights: (nsh_core::Points(44.0), nsh_core::Points(96.0)),
            limits: nsh_engine::Limits::standalone(),
            ui_sets: vec![registry()],
            runtime: None,
            support_dir: None,
            cache: nsh_engine::CacheOptions::off(),
            storage: None,
            clock: Default::default(),
            context: Default::default(),
            pinned: Default::default(),
            clipboard: None,
            host: Default::default(),
            picker: None,
            audio: None,
            windows: None,
            login_item: None,
            data_dir: None,
        };

        let engine = Engine::start(config, || ApproxTextEngine, LoggingSink)
            .map_err(|e| format!("Failed to start NSH destination extension engine: {e}"))?;

        if !host.wait_ready(Duration::from_secs(5)) {
            log::warn!("sharex-destination-extensions: timed out waiting for Extensions.activate()");
        }

        Ok(Arc::new(Self { _engine: engine, host }))
    }

    /// Installs this runtime globally into `sharex_uploaders::extensions`.
    pub fn install_global(self: &Arc<Self>) {
        sharex_uploaders::extensions::install_dispatcher(self.clone());
    }

    /// Returns the activation reports from `Extensions.activate(hostApi)`.
    pub fn activations(&self) -> Vec<ExtensionActivationReport> {
        self.host
            .activations
            .read()
            .map(|g| g.clone())
            .unwrap_or_default()
    }
}

impl Drop for DestinationExtensionRuntime {
    fn drop(&mut self) {
        if let Ok(mut tx) = self.host.call_tx.lock() {
            *tx = None;
        }
    }
}

impl ExtensionDestinationDispatcher for DestinationExtensionRuntime {
    fn list_providers(&self) -> Vec<ExtensionProviderMetadata> {
        let mut out: Vec<_> = self
            .host
            .providers
            .read()
            .map(|m| m.values().cloned().collect())
            .unwrap_or_default();
        out.sort_by(|a, b| a.name.cmp(&b.name));
        out
    }

    fn provider(&self, provider_id: &str) -> Option<ExtensionProviderMetadata> {
        self.host
            .providers
            .read()
            .ok()
            .and_then(|m| m.get(provider_id).cloned())
    }

    fn upload(&self, job: &Job, req: ExtensionUploadRequest) -> UploadResult {
        let call_id = self.host.next_id.fetch_add(1, Ordering::Relaxed);
        let handle_id = format!("fh-{call_id}");
        let byte_length = req.data.len();
        let text_content = if byte_length <= MAX_TEXT_INLINE_BYTES {
            std::str::from_utf8(&req.data).ok().map(str::to_owned)
        } else {
            None
        };

        if let Ok(mut handles) = self.host.file_handles.lock() {
            handles.insert(
                handle_id.clone(),
                ActiveFileHandle {
                    data: req.data,
                    file_name: req.file_name.clone(),
                    mime_type: req.mime_type.clone(),
                    job: job.clone(),
                },
            );
        }

        let (tx, rx) = oneshot::channel();
        if let Ok(mut pending) = self.host.pending_calls.lock() {
            pending.insert(call_id, tx);
        }

        let payload = serde_json::json!({
            "callId": call_id,
            "providerId": req.provider_id,
            "ctx": {
                "instanceId": req.instance_id,
                "instanceName": req.instance_name,
                "file": {
                    "id": handle_id,
                    "fileName": req.file_name,
                    "mimeType": req.mime_type,
                    "byteLength": byte_length,
                    "textContent": text_content,
                },
                "settings": req.settings,
                "secrets": req.secrets,
            }
        });

        let send_ok = self
            .host
            .call_tx
            .lock()
            .ok()
            .and_then(|g| g.as_ref().map(|sender| sender.send(payload.to_string()).is_ok()))
            .unwrap_or(false);

        let result = if !send_ok {
            UploadResult::error("Destination extension host is shut down.")
        } else {
            rx.blocking_recv()
                .unwrap_or_else(|_| UploadResult::error("Destination extension did not return a result."))
        };

        if let Ok(mut handles) = self.host.file_handles.lock() {
            handles.remove(&handle_id);
        }
        if let Ok(mut pending) = self.host.pending_calls.lock() {
            pending.remove(&call_id);
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::Mutex as StdMutex;
    use std::thread;

    use sharex_uploaders::config::UploadersConfig;
    use sharex_uploaders::custom::NoInteraction;
    use sharex_uploaders::instances::{DestinationInstance, DestinationRoute, FileTypeRef, PremadeFileType};
    use sharex_uploaders::routes::{FileTypeRouteTable, RouteTarget, upload_resolved_with_secrets};

    /// Serializes tests because `ACTIVE_HOST` / global dispatcher are process-wide.
    static TEST_LOCK: StdMutex<()> = StdMutex::new(());

    fn spawn_mock_server(response_body: &'static str) -> (String, thread::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock server");
        let addr = listener.local_addr().expect("local addr");
        let handle = thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
            let mut raw = Vec::new();
            let mut buf = [0u8; 4096];
            let mut content_len: Option<usize> = None;
            let mut header_end: Option<usize> = None;
            loop {
                match stream.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        raw.extend_from_slice(&buf[..n]);
                        if header_end.is_none()
                            && let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n")
                        {
                            header_end = Some(pos + 4);
                            let hdr = String::from_utf8_lossy(&raw[..pos]);
                            for line in hdr.lines() {
                                if let Some((k, v)) = line.split_once(':')
                                    && k.trim().eq_ignore_ascii_case("content-length")
                                {
                                    content_len = v.trim().parse::<usize>().ok();
                                }
                            }
                        }
                        if let (Some(end), Some(len)) = (header_end, content_len)
                            && raw.len() >= end + len
                        {
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }
            let req = String::from_utf8_lossy(&raw).into_owned();
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                response_body.len(),
                response_body
            );
            let _ = stream.write_all(resp.as_bytes());
            req
        });
        (format!("http://{addr}"), handle)
    }

    #[test]
    fn bundled_uguu_and_hastebin_extensions_activate_and_upload_end_to_end() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let rt = DestinationExtensionRuntime::start_default(None, || None).expect("start runtime");
        rt.install_global();

        let activations = rt.activations();
        assert_eq!(activations.len(), 3);
        assert!(activations.iter().all(|a| a.ok), "activations: {activations:?}");

        let providers = sharex_uploaders::extensions::list_providers();
        assert!(providers.iter().any(|p| p.id == "com.getsharex.dest.uguu"));
        assert!(providers.iter().any(|p| p.id == "com.getsharex.dest.hastebin"));

        // 1. Upload binary file through Uguu extension via FileTypeRouteTable!
        let (uguu_base, uguu_srv) = spawn_mock_server("https://example.invalid/abc123.png\n");
        let mut table = FileTypeRouteTable::default();
        let uguu_inst = DestinationInstance {
            id: "inst-uguu-1".into(),
            name: "My Uguu".into(),
            uploader: "ext:com.getsharex.dest.uguu".into(),
            settings: serde_json::json!({ "endpoint": format!("{uguu_base}/upload?output=text") }),
            accepts: vec![PremadeFileType::Images, PremadeFileType::OtherFiles],
            secret_ref: None,
        };
        table.instances.push(uguu_inst);
        table.routes.push(DestinationRoute {
            file_type: FileTypeRef::Premade(PremadeFileType::Images),
            instance_id: "inst-uguu-1".into(),
        });

        let job = Job::default();
        let cfg = UploadersConfig::default();
        let interaction: Arc<dyn sharex_uploaders::Interaction> = Arc::new(NoInteraction);
        let uguu_target = RouteTarget::Instance {
            id: "inst-uguu-1".into(),
            name: "My Uguu".into(),
            uploader: "ext:com.getsharex.dest.uguu".into(),
        };
        assert!(
            sharex_uploaders::instances::validate_target_config(&cfg, &table, None, &uguu_target).is_ok()
        );
        let res_uguu = upload_resolved_with_secrets(
            &job,
            &cfg,
            &table,
            None,
            &uguu_target,
            Arc::from(&b"\x89PNG\r\n\x1a\nfakepng"[..]),
            "shot.png",
            &interaction,
        );
        let received_uguu = uguu_srv.join().expect("mock server thread");
        assert!(res_uguu.is_success, "uguu failed: {:?}", res_uguu.errors);
        assert_eq!(res_uguu.url, "https://example.invalid/abc123.png");
        assert!(received_uguu.contains("name=\"files[]\""), "expected multipart files[]");
        assert!(received_uguu.contains("filename=\"shot.png\""));

        // 2. Upload text through Hastebin extension with Bearer token!
        let (haste_base, haste_srv) = spawn_mock_server(r#"{"key":"xyz789"}"#);
        let haste_inst = DestinationInstance {
            id: "inst-haste-1".into(),
            name: "My Hastebin".into(),
            uploader: "ext:com.getsharex.dest.hastebin".into(),
            settings: serde_json::json!({
                "customDomain": haste_base,
                "apiKey": "secret-token-42",
                "syntaxHighlighting": true
            }),
            accepts: vec![PremadeFileType::Text],
            secret_ref: None,
        };
        table.instances.push(haste_inst);
        table.routes.push(DestinationRoute {
            file_type: FileTypeRef::Premade(PremadeFileType::Text),
            instance_id: "inst-haste-1".into(),
        });

        let haste_target = RouteTarget::Instance {
            id: "inst-haste-1".into(),
            name: "My Hastebin".into(),
            uploader: "ext:com.getsharex.dest.hastebin".into(),
        };
        assert!(
            sharex_uploaders::instances::validate_target_config(&cfg, &table, None, &haste_target).is_ok()
        );
        let res_text = upload_resolved_with_secrets(
            &job,
            &cfg,
            &table,
            None,
            &haste_target,
            Arc::from(&b"fn main() { println!(\"hello\"); }"[..]),
            "snippet.rs",
            &interaction,
        );
        let received_haste = haste_srv.join().expect("mock haste server");
        assert!(res_text.is_success, "hastebin failed: {:?}", res_text.errors);
        assert_eq!(res_text.url, format!("{haste_base}/xyz789.rs"));
        assert!(received_haste.contains("POST /documents HTTP/1.1"));
        assert!(received_haste.to_ascii_lowercase().contains("authorization: bearer secret-token-42"));

        sharex_uploaders::extensions::clear_dispatcher();
    }

    #[test]
    fn failing_extension_does_not_prevent_other_extensions_from_activating() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut broken = LaunchedExtension::default();
        broken.id = "com.getsharex.dest.broken".to_owned();
        broken.version = "1.0.0".to_owned();
        broken.build = 1;
        broken.api = nsh_engine::package::ApiVersion::new(1, 0);
        broken.code = BundleCode::Source("export default function () { throw new Error('boom'); }".to_owned());

        let mut exts = bundled_extensions();
        exts.push(broken);

        let rt = DestinationExtensionRuntime::start_with_extensions(exts, || None).expect("start runtime");
        let activations = rt.activations();
        let bad = activations
            .iter()
            .find(|a| a.id == "com.getsharex.dest.broken")
            .unwrap_or_else(|| panic!("missing broken report in activations: {activations:?}"));
        assert!(!bad.ok);
        assert!(bad.error.as_deref().unwrap_or("").contains("boom"));
        assert!(rt.provider("com.getsharex.dest.uguu").is_some());
        assert!(rt.provider("com.getsharex.dest.hastebin").is_some());
    }

    /// A fake proxy on loopback that answers `answers` requests and reports each request line.
    fn fake_proxy(answers: usize) -> (u16, std::sync::mpsc::Receiver<String>) {
        use std::io::BufRead;
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind fake proxy");
        let port = listener.local_addr().expect("local addr").port();
        let (tx, rx) = std::sync::mpsc::channel();
        thread::spawn(move || {
            for _ in 0..answers {
                let Ok((mut stream, _)) = listener.accept() else { return };
                let mut reader = std::io::BufReader::new(&stream);
                let (mut first, mut line) = (String::new(), String::new());
                let _ = reader.read_line(&mut first);
                while reader.read_line(&mut line).unwrap_or(0) > 0 && line != "\r\n" {
                    line.clear();
                }
                let _ = tx.send(first.trim_end().to_owned());
                let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok");
            }
        });
        (port, rx)
    }

    #[test]
    fn extension_requests_use_the_proxy_before_and_after_an_upload() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let (first_port, first) = fake_proxy(1);
        let (second_port, second) = fake_proxy(1);
        let port = Arc::new(std::sync::atomic::AtomicU16::new(first_port));
        let reader_port = port.clone();
        let proxy = move || {
            Some(ProxySettings {
                method: "Manual".into(),
                host: "127.0.0.1".into(),
                port: reader_port.load(Ordering::Relaxed).into(),
                ..Default::default()
            })
        };
        // 192.0.2.1 is a documentation address: only the fake proxy can answer for it.
        let mut extension = LaunchedExtension::default();
        extension.id = "com.getsharex.dest.proxytest".to_owned();
        extension.version = "1.0.0".to_owned();
        extension.build = 1;
        extension.api = nsh_engine::package::ApiVersion::new(1, 0);
        extension.code = BundleCode::Source(
            "export default async function (host) { \
                 await host.http.request({ url: 'http://192.0.2.1:9/activate' }); \
                 return host.registerDestination({ id: 'proxytest', name: 'Proxy test', upload: async () => { \
                     await host.http.request({ url: 'http://192.0.2.1:9/upload' }); \
                     return { ok: true }; \
                 } }); \
             }"
            .to_owned(),
        );

        let rt = DestinationExtensionRuntime::start_with_extensions(vec![extension], proxy).expect("start runtime");
        let wait = Duration::from_secs(5);
        assert_eq!(first.recv_timeout(wait).as_deref(), Ok("GET http://192.0.2.1:9/activate HTTP/1.1"));

        // A changed setting applies to the next request, without a restart.
        port.store(second_port, Ordering::Relaxed);
        let result = rt.upload(
            &Job::default(),
            ExtensionUploadRequest {
                provider_id: "proxytest".into(),
                instance_id: "i".into(),
                instance_name: "n".into(),
                data: Arc::from(&b"x"[..]),
                file_name: "x.txt".into(),
                mime_type: "text/plain".into(),
                settings: Default::default(),
                secrets: Default::default(),
            },
        );
        assert!(result.is_success, "{:?}", result.errors);
        assert_eq!(second.recv_timeout(wait).as_deref(), Ok("GET http://192.0.2.1:9/upload HTTP/1.1"));
    }
}
