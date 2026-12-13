//! Opening URLs, files and folders with the system (`URLHelpers.OpenURL`, `FileHelpers.OpenFile`,
//! `FileHelpers.OpenFolderWithFile`).

use std::path::Path;
use std::process::Command;
use std::sync::RwLock;

/// `HelpersOptions.BrowserPath`: the program links open in, empty for the system's default browser.
static BROWSER_PATH: RwLock<String> = RwLock::new(String::new());

/// Sets the program [`open_url`] opens links in (`ApplicationConfig.BrowserPath`); empty for the default browser.
pub fn set_browser_path(path: &str) {
    if let Ok(mut current) = BROWSER_PATH.write()
        && *current != path
    {
        *current = path.to_string();
    }
}

/// The program links open in, when one is set.
fn browser_path() -> Option<String> {
    BROWSER_PATH.read().ok().map(|p| p.trim().to_string()).filter(|p| !p.is_empty())
}

/// How [`open_url`] opens `url`: with the chosen browser, the URL its one argument, or with the system.
fn url_opener(url: &str, browser: Option<String>) -> Option<Command> {
    let mut command = Command::new(browser?);
    command.arg(url);
    Some(command)
}

/// Validates that `raw` is a trimmed `http://` or `https://` URL with a non-empty host and no whitespace or control
/// characters (`URLHelpers.OpenURL`).
pub fn validate_open_url(raw: &str) -> Option<&str> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return None;
    }
    let rest = if trimmed.get(..7).is_some_and(|s| s.eq_ignore_ascii_case("http://")) {
        &trimmed[7..]
    } else if trimmed.get(..8).is_some_and(|s| s.eq_ignore_ascii_case("https://")) {
        &trimmed[8..]
    } else {
        return None;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || authority.contains('\\') {
        return None;
    }
    let host_port = authority.rsplit_once('@').map_or(authority, |(_, hp)| hp);
    let host = if host_port.starts_with('[') {
        let end = host_port.find(']')?;
        let after = &host_port[end + 1..];
        if !after.is_empty() {
            let port = after.strip_prefix(':')?;
            if port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
        }
        &host_port[..=end]
    } else {
        match host_port.rsplit_once(':') {
            Some((h, port)) => {
                if port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) {
                    return None;
                }
                h
            }
            None => host_port,
        }
    };
    if host.is_empty() || host == "[]" {
        return None;
    }
    Some(trimmed)
}

/// Strips userinfo, path, query, and fragment from `raw` before logging, returning `<redacted>` if unparseable.
pub fn redact_url_for_log(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return "<redacted>".into();
    }
    let Some((scheme, rest)) = trimmed.split_once("://") else {
        return "<redacted>".into();
    };
    if scheme.is_empty() || !scheme.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.')) {
        return "<redacted>".into();
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host_port = authority.rsplit_once('@').map_or(authority, |(_, hp)| hp);
    if host_port.is_empty() || host_port.contains('\\') {
        return "<redacted>".into();
    }
    format!("{scheme}://{host_port}")
}

/// The Windows folder the system programs below are started from, by their full path: `Command` looks for a bare name
/// in ShareX's own folder before System32, and another program of the same name could be there. `%SystemRoot%` is not
/// read, since whoever starts ShareX sets its environment; `C:\Windows` only when the system does not say.
#[cfg(windows)]
fn windows_folder() -> std::path::PathBuf {
    crate::sys::windows_folder().unwrap_or_else(|| std::path::PathBuf::from(r"C:\Windows"))
}

/// `<Windows>\System32\rundll32.exe`, which opens a URL with the system's default browser.
#[cfg(windows)]
fn rundll32_path(windows: &Path) -> std::path::PathBuf {
    windows.join("System32").join("rundll32.exe")
}

/// `<Windows>\explorer.exe`, which opens a file or a folder and shows a file in its folder.
#[cfg(windows)]
fn explorer_path(windows: &Path) -> std::path::PathBuf {
    windows.join("explorer.exe")
}

pub fn open_url(url: &str) {
    let Some(valid) = validate_open_url(url) else {
        log::warn!("refused to open invalid URL: {}", redact_url_for_log(url));
        return;
    };
    // `URLHelpers.OpenURL`: the chosen browser with the URL, and nothing else when it fails to start.
    if let Some(mut command) = url_opener(valid, browser_path()) {
        if let Err(e) = command.spawn() {
            log::error!("cannot open {} in the chosen browser: {e}", redact_url_for_log(valid));
        }
        return;
    }
    #[cfg(target_os = "windows")]
    let r = Command::new(rundll32_path(&windows_folder()))
        .args(["url.dll,FileProtocolHandler", valid])
        .spawn();
    #[cfg(target_os = "macos")]
    let r = Command::new("open").arg(valid).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let r = Command::new("xdg-open").arg(valid).spawn();
    if let Err(e) = r {
        log::error!("cannot open {}: {e}", redact_url_for_log(valid));
    }
}

/// Opens a file or folder with its default application.
pub fn open_path(path: &Path) {
    #[cfg(target_os = "windows")]
    let result = Command::new(explorer_path(&windows_folder())).arg(path).spawn();
    #[cfg(target_os = "macos")]
    let result = Command::new("open").arg(path).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let result = Command::new("xdg-open").arg(path).spawn();
    if let Err(e) = result {
        log::error!("cannot open {}: {e}", path.display());
    }
}

/// Opens the folder of `path` with the file selected.
pub fn show_in_explorer(path: &Path) {
    #[cfg(target_os = "windows")]
    let result = Command::new(explorer_path(&windows_folder()))
        .arg(format!("/select,{}", path.display()))
        .spawn();
    #[cfg(target_os = "macos")]
    let result = Command::new("open").arg("-R").arg(path).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let result = Command::new("xdg-open")
        .arg(path.parent().unwrap_or(path))
        .spawn();
    if let Err(e) = result {
        log::error!("cannot show {}: {e}", path.display());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn windows_programs_start_from_the_windows_folder() {
        let windows = Path::new(r"D:\Windows");
        assert_eq!(rundll32_path(windows), Path::new(r"D:\Windows\System32\rundll32.exe"));
        assert_eq!(explorer_path(windows), Path::new(r"D:\Windows\explorer.exe"));
    }

    #[cfg(windows)]
    #[test]
    fn the_windows_folder_is_the_systems() {
        let windows = windows_folder();
        assert!(windows.is_absolute(), "{}", windows.display());
        assert!(explorer_path(&windows).is_file(), "{}", explorer_path(&windows).display());
        assert!(rundll32_path(&windows).is_file(), "{}", rundll32_path(&windows).display());
    }

    #[test]
    fn links_open_in_the_chosen_browser_when_there_is_one() {
        assert!(url_opener("https://example.com/", None).is_none(), "the system opens it");
        let command = url_opener("https://example.com/a b", Some("C:/Browsers/firefox.exe".into())).expect("the browser");
        assert_eq!(command.get_program(), "C:/Browsers/firefox.exe");
        // The URL is one argument, spaces and all.
        assert_eq!(command.get_args().collect::<Vec<_>>(), ["https://example.com/a b"]);
    }

    #[test]
    fn validate_open_url_accepts_http_and_https_and_trims() {
        assert_eq!(validate_open_url("https://getsharex.com"), Some("https://getsharex.com"));
        assert_eq!(validate_open_url("  HTTP://Example.COM:8080/a/b?c=1#d  "), Some("HTTP://Example.COM:8080/a/b?c=1#d"));
        assert_eq!(validate_open_url("Https://[::1]:3000/callback"), Some("Https://[::1]:3000/callback"));
    }

    #[test]
    fn validate_open_url_rejects_unsafe_schemes_flags_and_controls() {
        for bad in [
            "",
            "   ",
            "file:///etc/passwd",
            "ftp://example.com/file",
            "javascript:alert(1)",
            "ms-msdt:id",
            r"\\attacker\share\payload.hta",
            r"C:\Windows\System32\calc.exe",
            "payload.lnk",
            "-aCalculator",
            "--args https://example.com",
            "https://example.com/with space",
            "https://example.com/with\nnewline",
            "https://example.com/with\x00nul",
            "https://example.com/with\x1bctrl",
            "https://",
            "https:///path",
            "https://user@",
            "https://:8080/path",
            "https://example.com:abc/path",
            "https://attacker\\share/path",
            "abcdefé",
            "abcdefgé",
            "éhttp://example.com",
        ] {
            assert_eq!(validate_open_url(bad), None, "expected rejection for {bad:?}");
        }
    }

    #[test]
    fn redact_url_for_log_strips_userinfo_path_query_and_fragment() {
        assert_eq!(
            redact_url_for_log("https://user:secret@api.example.com:8443/oauth/callback?code=abc&state=xyz#frag"),
            "https://api.example.com:8443"
        );
        assert_eq!(redact_url_for_log("http://example.com?token=secret"), "http://example.com");
        assert_eq!(redact_url_for_log("https://example.com/a/b"), "https://example.com");
        assert_eq!(
            redact_url_for_log("https://imgur.com/delete/SECRET_DELETE_HASH"),
            "https://imgur.com"
        );
        assert_eq!(redact_url_for_log("file:///etc/passwd"), "<redacted>");
        assert_eq!(redact_url_for_log("-aCalculator"), "<redacted>");
        assert_eq!(redact_url_for_log("not a url"), "<redacted>");
        assert_eq!(redact_url_for_log("https://user@"), "<redacted>");
        assert_eq!(redact_url_for_log("https://attacker\\share/path"), "<redacted>");
    }
}
