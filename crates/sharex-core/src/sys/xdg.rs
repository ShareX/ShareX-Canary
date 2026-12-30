//! The XDG user folders the way .NET finds them on Linux (`Environment.GetFolderPathCore.Unix.cs`,
//! `ReadXdgDirectory`), so the Rust app looks for the personal folder where ShareX 22.5 for Linux put it.
//!
//! `dirs::document_dir` reads only `user-dirs.dirs` and has no fallback, so without that file the default personal
//! folder became `~/ShareX` instead of .NET's `~/Documents/ShareX`, and every setting looked reset.

use std::path::{Path, PathBuf};

/// `Environment.GetFolderPath(SpecialFolder.MyDocuments)` on Linux: `XDG_DOCUMENTS_DIR` when it is an absolute
/// path, else its line in `$XDG_CONFIG_HOME/user-dirs.dirs` (`~/.config` when that is unset or relative), else
/// `~/Documents`. `None` without a home folder.
#[cfg(all(unix, not(target_os = "macos")))]
pub fn documents_dir() -> Option<PathBuf> {
    let home = dirs::home_dir()?;
    let config_home = std::env::var("XDG_CONFIG_HOME").ok();
    let user_dirs = std::fs::read_to_string(
        config_folder(&home, config_home.as_deref()).join("user-dirs.dirs"),
    )
    .ok();
    let env = std::env::var("XDG_DOCUMENTS_DIR").ok();
    Some(read_xdg_directory(
        &home,
        "XDG_DOCUMENTS_DIR",
        "Documents",
        env.as_deref(),
        user_dirs.as_deref(),
    ))
}

/// `GetXdgConfig`: `XDG_CONFIG_HOME` when it is an absolute path, else `~/.config`.
pub(crate) fn config_folder(home: &Path, xdg_config_home: Option<&str>) -> PathBuf {
    match xdg_config_home {
        Some(config) if config.starts_with('/') => PathBuf::from(config),
        _ => home.join(".config"),
    }
}

/// `ReadXdgDirectory`: `env` (the variable `key`) when it is an absolute path; else the first line of `user_dirs`
/// (`user-dirs.dirs`) that reads `key="$HOME/..."` or `key="/..."`; else `home/fallback`.
pub(crate) fn read_xdg_directory(
    home: &Path,
    key: &str,
    fallback: &str,
    env: Option<&str>,
    user_dirs: Option<&str>,
) -> PathBuf {
    if let Some(path) = env.filter(|p| p.starts_with('/')) {
        return PathBuf::from(path);
    }
    for line in user_dirs.unwrap_or("").lines() {
        if let Some(path) = parse_user_dirs_line(line, key) {
            return match path.strip_prefix("$HOME/") {
                Some(relative) => join_like_dotnet(home, relative),
                None => PathBuf::from(path),
            };
        }
    }
    home.join(fallback)
}

/// `Path.Join(home, relative)`: the two with one `/` between them unless one is already there. Unlike `Path::join`,
/// a `relative` that starts with `/` (`$HOME//Docs`) stays inside `home`.
fn join_like_dotnet(home: &Path, relative: &str) -> PathBuf {
    let home = home.to_string_lossy();
    if relative.is_empty() {
        return PathBuf::from(home.as_ref());
    }
    if home.ends_with('/') || relative.starts_with('/') {
        PathBuf::from(format!("{home}{relative}"))
    } else {
        PathBuf::from(format!("{home}/{relative}"))
    }
}

/// One `user-dirs.dirs` line, parsed as .NET does: leading spaces, `key`, optional spaces, `=`, optional spaces, a
/// quoted value that starts with `$HOME/` or `/`. The value is up to the next quote, with no escapes. The length
/// checks are .NET's, so a value too short for them is skipped there and here alike.
fn parse_user_dirs_line<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let rest = line.trim_start_matches([' ', '\t']).strip_prefix(key)?;
    let rest = rest.trim_start_matches([' ', '\t']);
    if rest.len() <= 4 || !rest.starts_with('=') {
        return None;
    }
    let rest = rest[1..].trim_start_matches([' ', '\t']);
    if rest.len() <= 3 || !rest.starts_with('"') {
        return None;
    }
    let value = &rest[1..];
    let start = if value.starts_with("$HOME/") {
        "$HOME/".len()
    } else if value.starts_with('/') {
        0
    } else {
        return None;
    };
    // .NET needs a closing quote after the prefix with something before it (`endPos <= pos`).
    let end = value[start..].find('"')?;
    (end > 0).then(|| &value[..start + end])
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOME: &str = "/home/u";

    fn read(env: Option<&str>, user_dirs: Option<&str>) -> PathBuf {
        read_xdg_directory(
            Path::new(HOME),
            "XDG_DOCUMENTS_DIR",
            "Documents",
            env,
            user_dirs,
        )
    }

    #[test]
    fn without_the_variable_or_the_file_it_is_documents_in_home() {
        assert_eq!(read(None, None), PathBuf::from("/home/u/Documents"));
        assert_eq!(read(Some(""), Some("")), PathBuf::from("/home/u/Documents"));
    }

    #[test]
    fn an_absolute_variable_wins_and_a_relative_one_is_ignored() {
        let file = "XDG_DOCUMENTS_DIR=\"$HOME/Docs\"\n";
        assert_eq!(
            read(Some("/data/docs"), Some(file)),
            PathBuf::from("/data/docs")
        );
        assert_eq!(
            read(Some("docs"), Some(file)),
            PathBuf::from("/home/u/Docs")
        );
    }

    #[test]
    fn the_file_is_read_like_dotnet_reads_it() {
        let file = "# This file is written by xdg-user-dirs-update\n\
                    XDG_DESKTOP_DIR=\"$HOME/Desktop\"\n\
                    \x20 XDG_DOCUMENTS_DIR = \"$HOME/Dokumenter\"\n";
        assert_eq!(read(None, Some(file)), PathBuf::from("/home/u/Dokumenter"));
        assert_eq!(
            read(None, Some("XDG_DOCUMENTS_DIR=\"/srv/docs\"")),
            PathBuf::from("/srv/docs")
        );
        // `Path.Join` keeps a doubled slash inside home, where `Path::join` would start again at the root.
        assert_eq!(
            read(None, Some("XDG_DOCUMENTS_DIR=\"$HOME//Docs\"")),
            PathBuf::from("/home/u//Docs")
        );
        // Not `$HOME/` nor absolute, commented out, or with no closing quote: .NET skips the line.
        for skipped in [
            "XDG_DOCUMENTS_DIR=\"Documents2\"",
            "#XDG_DOCUMENTS_DIR=\"$HOME/Other\"",
            "XDG_DOCUMENTS_DIR=\"$HOME/Other",
            "XDG_DOCUMENTS_DIR=$HOME/Other",
            "XDG_DOCUMENTS_DIR=\"$HOME/\"",
        ] {
            assert_eq!(
                read(None, Some(skipped)),
                PathBuf::from("/home/u/Documents"),
                "{skipped}"
            );
        }
        // The first line that parses wins.
        let two = "XDG_DOCUMENTS_DIR=\"bad\"\nXDG_DOCUMENTS_DIR=\"$HOME/A\"\nXDG_DOCUMENTS_DIR=\"$HOME/B\"";
        assert_eq!(read(None, Some(two)), PathBuf::from("/home/u/A"));
    }

    #[test]
    fn the_config_folder_follows_an_absolute_xdg_config_home() {
        assert_eq!(
            config_folder(Path::new(HOME), None),
            PathBuf::from("/home/u/.config")
        );
        assert_eq!(
            config_folder(Path::new(HOME), Some("rel")),
            PathBuf::from("/home/u/.config")
        );
        assert_eq!(
            config_folder(Path::new(HOME), Some("/etc/u")),
            PathBuf::from("/etc/u")
        );
    }
}
