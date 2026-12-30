//! KDE Plasma's windows. On Wayland xcap only sees the Xwayland ones, and KWin offers no foreign-toplevel protocol, so
//! the list comes from KWin itself over D-Bus: a short script reports every window (stacking order, active window and
//! geometry), and KRunner's window runner activates one and tells cheaply when the list changed. Neither needs a
//! restricted interface.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use anyhow::{Context as _, Result};
use futures_util::StreamExt as _;
use zbus::OwnedVariant;
use zbus::{Connection, MessageStream};

const KWIN: &str = "org.kde.KWin";
/// Where the script sends its report: a method call on ShareX's own connection.
const REPORT_PATH: &str = "/com/getsharex/KWinWindows";
const REPORT_INTERFACE: &str = "com.getsharex.KWinWindows";
const REPORT_MEMBER: &str = "Report";
/// How long KWin gets to answer. A query takes a few milliseconds.
const DEADLINE: Duration = Duration::from_millis(1500);

/// One window, its rectangle in logical desktop coordinates.
#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
pub(crate) struct Window {
    /// KWin's `internalId`, `{uuid}`.
    pub id: String,
    pub title: String,
    pub app: String,
    pub pid: u32,
    /// `[x, y, width, height]` of the frame.
    pub frame: [f64; 4],
    pub minimized: bool,
    pub active: bool,
    /// On the current virtual desktop.
    pub current: bool,
}

impl Window {
    pub(crate) fn handle(&self) -> u64 {
        handle_of(&self.id)
    }
}

/// The handle of a KWin window: the first 64 bits of its UUID, 0 when `id` is not one.
fn handle_of(id: &str) -> u64 {
    let hex: String = id
        .chars()
        .filter(char::is_ascii_hexdigit)
        .take(16)
        .collect();
    u64::from_str_radix(&hex, 16).unwrap_or(0)
}

/// The `{uuid}` of a match id.
fn window_id(match_id: &str) -> &str {
    match_id.split_once('_').map_or(match_id, |(_, id)| id)
}

/// A KDE Wayland session.
pub(crate) fn available() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_some()
        && std::env::var("XDG_CURRENT_DESKTOP")
            .is_ok_and(|d| d.split(':').any(|p| p.eq_ignore_ascii_case("KDE")))
}

/// Every application window, topmost first. `None` outside KDE or when KWin does not answer.
pub(crate) fn windows() -> Option<Vec<Window>> {
    on_bus("windows", query)
}

/// The listed windows' ids and titles, without running a script: for noticing changes.
pub(crate) fn summary() -> Option<Vec<(u64, String)>> {
    on_bus("summary", async |conn| {
        let mut list: Vec<(u64, String)> = matches(&conn)
            .await?
            .into_iter()
            .map(|(id, title)| (handle_of(window_id(&id)), title))
            .collect();
        list.sort();
        Ok(list)
    })
}

/// Restores and raises the window `handle`, switching to its desktop. Whether KWin was asked to.
pub(crate) fn activate(handle: u64) -> bool {
    on_bus("activate", async move |conn| {
        let (id, _) = matches(&conn)
            .await?
            .into_iter()
            .find(|(id, _)| handle_of(window_id(id)) == handle)
            .context("no such window")?;
        conn.call_method(
            Some(KWIN),
            "/WindowsRunner",
            Some("org.kde.krunner1"),
            "Run",
            &(id.as_str(), ""),
        )
        .await?;
        Ok(())
    })
    .is_some()
}

/// Runs `job` on the session bus, on a thread of its own so the caller's async runtime, if any, is not involved.
fn on_bus<T: Send + 'static>(
    what: &'static str,
    job: impl AsyncFnOnce(Connection) -> Result<T> + Send + 'static,
) -> Option<T> {
    if !available() {
        return None;
    }
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .name(format!("kwin-{what}"))
        .spawn(move || {
            let result = zruntime::block_on(async { job(Connection::session().await?).await });
            let _ = tx.send(result);
        })
        .ok()?;
    match rx.recv_timeout(DEADLINE) {
        Ok(Ok(value)) => Some(value),
        Ok(Err(e)) => {
            log::warn!("KWin {what} failed: {e:#}");
            None
        }
        Err(_) => {
            log::warn!("KWin {what} did not answer within {DEADLINE:?}");
            None
        }
    }
}

/// `(match id, title)` of every window KRunner's window runner lists. A match id is `<action>_{uuid}`.
async fn matches(conn: &Connection) -> Result<Vec<(String, String)>> {
    type Match = (
        String,
        String,
        String,
        i32,
        f64,
        HashMap<String, OwnedVariant>,
    );
    let reply = conn
        .call_method(
            Some(KWIN),
            "/WindowsRunner",
            Some("org.kde.krunner1"),
            "Match",
            &"",
        )
        .await?;
    let list: Vec<Match> = reply.body().deserialize()?;
    Ok(list.into_iter().map(|m| (m.0, m.1)).collect())
}

/// The script KWin runs, reporting to the bus name `name`. `skipTaskbar` leaves out helpers such as the Xwayland
/// Video Bridge.
fn script(name: &str) -> String {
    format!(
        r#"var list = workspace.stackingOrder.filter(function (w) {{
    return !w.deleted && !w.skipTaskbar && (w.normalWindow || w.dialog || w.utility);
}}).map(function (w) {{
    var g = w.frameGeometry;
    return {{
        id: String(w.internalId),
        title: w.caption,
        app: String(w.resourceClass),
        pid: w.pid,
        frame: [g.x, g.y, g.width, g.height],
        minimized: w.minimized,
        active: w === workspace.activeWindow,
        current: w.onAllDesktops || w.desktops.indexOf(workspace.currentDesktop) >= 0
    }};
}}).reverse();
callDBus("{name}", "{REPORT_PATH}", "{REPORT_INTERFACE}", "{REPORT_MEMBER}", JSON.stringify(list));
"#
    )
}

/// Loads the script, waits for its report and unloads it.
async fn query(conn: Connection) -> Result<Vec<Window>> {
    static COUNT: AtomicU32 = AtomicU32::new(0);
    let plugin = format!(
        "sharex-windows-{}-{}",
        std::process::id(),
        COUNT.fetch_add(1, Ordering::Relaxed)
    );
    let name = conn.unique_name().context("no bus name")?.to_string();
    let dir = std::env::var_os("XDG_RUNTIME_DIR").context("XDG_RUNTIME_DIR is not set")?;
    let path = std::path::Path::new(&dir).join(format!("{plugin}.js"));
    std::fs::write(&path, script(&name))?;

    // Listening starts before the script runs, so the report can't be missed.
    let mut incoming = MessageStream::from(&conn);
    let run = async {
        let file = path
            .to_str()
            .context("the runtime folder's path is not UTF-8")?;
        let id: i32 = conn
            .call_method(
                Some(KWIN),
                "/Scripting",
                Some("org.kde.kwin.Scripting"),
                "loadScript",
                &(file, plugin.as_str()),
            )
            .await?
            .body()
            .deserialize()?;
        anyhow::ensure!(id >= 0, "KWin did not load the window script");
        conn.call_method(
            Some(KWIN),
            format!("/Scripting/Script{id}").as_str(),
            Some("org.kde.kwin.Script"),
            "run",
            &(),
        )
        .await?;
        while let Some(message) = incoming.next().await {
            let message = message?;
            if message
                .header()
                .member()
                .is_some_and(|m| m.as_str() == REPORT_MEMBER)
            {
                let report: String = message.body().deserialize()?;
                conn.reply(&message.header(), &()).await?;
                return Ok(serde_json::from_str(&report)?);
            }
        }
        anyhow::bail!("the bus closed before KWin reported")
    };
    let runtime = zruntime::SharedRuntime::running().context("no runtime")?;
    let result = runtime
        .timeout(DEADLINE - Duration::from_millis(200), run)
        .await;
    let _ = conn
        .call_method(
            Some(KWIN),
            "/Scripting",
            Some("org.kde.kwin.Scripting"),
            "unloadScript",
            &plugin.as_str(),
        )
        .await;
    let _ = std::fs::remove_file(&path);
    result.map_err(|_| anyhow::anyhow!("KWin's window script did not report"))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_handle_is_the_start_of_the_uuid() {
        assert_eq!(
            handle_of("{c1b2a473-01a0-438a-8071-c40825ad4c95}"),
            0xc1b2_a473_01a0_438a
        );
        assert_eq!(
            handle_of(window_id("0_{c1b2a473-01a0-438a-8071-c40825ad4c95}")),
            0xc1b2_a473_01a0_438a
        );
        assert_eq!(handle_of(""), 0);
    }

    #[test]
    #[ignore = "needs a running KDE Wayland session"]
    fn lists_the_real_windows() {
        let list = windows().expect("KWin answered");
        for w in &list {
            println!(
                "{:x} {} {:?} active={} {:?}",
                w.handle(),
                w.app,
                w.frame,
                w.active,
                w.title
            );
        }
        assert!(!list.is_empty());
        assert_eq!(summary().map(|s| s.is_empty()), Some(false));
    }
}
