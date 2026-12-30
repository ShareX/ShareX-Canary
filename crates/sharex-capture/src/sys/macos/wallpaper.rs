//! The desktop wallpaper on macOS (`MacOSDesktopWallpaperService`): the current desktop's picture from System Events
//! (`osascript`), and its placement from the current Space's settings in the `com.apple.desktop` defaults (`defaults
//! read`), Fill when they cannot be read.
//!
//! The parsers take text and are tested on every system; only the commands need macOS.

// Everything but the tests' fixtures is reached from `lookup`, which only macOS builds call.
#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

use crate::{DesktopWallpaper, WallpaperLayout};
use std::path::PathBuf;
use std::time::Duration;

/// How long a command may take (`WaitForExit(2000)`).
const COMMAND_TIMEOUT: Duration = Duration::from_millis(2000);

const APPLE_SCRIPT: &str =
    "tell application \"System Events\" to get POSIX path of (picture of current desktop as alias)";

/// The desktop wallpaper (`TryGetDesktopWallpaper`).
pub(crate) fn lookup() -> Option<DesktopWallpaper> {
    let path = run("osascript", &["-e", APPLE_SCRIPT])?;
    let path = PathBuf::from(path.trim());
    if path.as_os_str().is_empty() || !path.is_file() {
        return None;
    }
    Some(DesktopWallpaper {
        path,
        layout: layout().unwrap_or(WallpaperLayout::Fill),
    })
}

/// The current Space's wallpaper layout (`TryGetDesktopWallpaperLayout`).
fn layout() -> Option<WallpaperLayout> {
    let uuid = current_space_uuid(&run("defaults", &["read", "com.apple.spaces"])?)
        .filter(|u| !u.trim().is_empty())?;
    let block = desktop_settings_block(
        &run("defaults", &["read", "com.apple.desktop", "Background"])?,
        &uuid,
    )?;
    Some(map_layout(
        assigned_value(&block, "Placement").as_deref(),
        assigned_value(&block, "ImageScaling").as_deref(),
    ))
}

/// A command's output when it exits with 0 and prints something (`TryRunProcess`).
fn run(program: &str, args: &[&str]) -> Option<String> {
    crate::sys::process::run(program, args, COMMAND_TIMEOUT)
        .filter(|r| r.success && !r.stdout.trim().is_empty())
        .map(|r| r.stdout)
}

/// The layout from the settings' `Placement`, else their `ImageScaling` (`MapDesktopWallpaperLayout`).
pub(crate) fn map_layout(placement: Option<&str>, scaling: Option<&str>) -> WallpaperLayout {
    match placement.map(str::trim) {
        Some("Center") => return WallpaperLayout::Center,
        Some("Tile") => return WallpaperLayout::Tile,
        Some("StretchToFillScreen") => return WallpaperLayout::Stretch,
        Some("FitToScreen") => return WallpaperLayout::Fit,
        Some("FillScreen") => return WallpaperLayout::Fill,
        _ => {}
    }
    match scaling.map(str::trim) {
        Some("none") => WallpaperLayout::Center,
        Some("proportionally" | "proportionallyDown") => WallpaperLayout::Fit,
        Some("axesIndependently") => WallpaperLayout::Stretch,
        _ => WallpaperLayout::Fill,
    }
}

/// The current Space's UUID in `defaults read com.apple.spaces` (`TryGetCurrentSpaceUuid`): the first `uuid = "..."`
/// after a `Current Space` line. It can be empty (the main display's first Space).
pub(crate) fn current_space_uuid(spaces: &str) -> Option<String> {
    let mut in_current = false;
    for raw in spaces.split('\n') {
        let line = raw.trim();
        if line.starts_with("\"Current Space\"") || line.starts_with("Current Space") {
            in_current = true;
            continue;
        }
        if in_current
            && line.starts_with("uuid =")
            && let (Some(first), Some(last)) = (line.find('"'), line.rfind('"'))
            && last > first
        {
            return Some(line[first + 1..last].to_string());
        }
    }
    None
}

/// The `default = { ... }` block inside the `"<uuid>" = { ... }` entry of `defaults read com.apple.desktop
/// Background` (`TryExtractDesktopSettingsBlock`), its lines trimmed and ended with a newline.
///
/// ShareX looks for the text `"<uuid>"` and `default = {` at the start of a line, but `defaults` pads the space before
/// a dictionary's brace (`default =     {`) and leaves a UUID key unquoted when it can, so ShareX finds no block in
/// that output and falls back to Fill. Here any spacing and an unquoted key are accepted too.
pub(crate) fn desktop_settings_block(desktop: &str, uuid: &str) -> Option<String> {
    let count = |s: &str, c: char| s.chars().filter(|&x| x == c).count() as i32;
    let quoted = format!("\"{uuid}\"");
    let opens_entry = |line: &str| {
        line.starts_with(&quoted)
            || line
                .strip_prefix(uuid)
                .is_some_and(|rest| rest.starts_with([' ', '\t', '=']))
    };
    let opens_default = |line: &str| {
        line.strip_prefix("default")
            .map(str::trim_start)
            .and_then(|rest| rest.strip_prefix('='))
            .is_some_and(|rest| rest.trim_start().starts_with('{'))
    };
    let mut block = String::new();
    let (mut in_uuid, mut in_default) = (false, false);
    let (mut depth, mut default_depth) = (0i32, 0i32);
    for raw in desktop.split('\n') {
        let line = raw.trim();
        if !in_uuid {
            if opens_entry(line) {
                in_uuid = true;
                depth += count(line, '{') - count(line, '}');
            }
            continue;
        }
        if !in_default && opens_default(line) {
            in_default = true;
            default_depth = depth + count(line, '{') - count(line, '}');
            block.push_str(line);
            block.push('\n');
            depth = default_depth;
            continue;
        }
        depth += count(line, '{') - count(line, '}');
        if in_default {
            block.push_str(line);
            block.push('\n');
            if depth < default_depth {
                return Some(block);
            }
        }
        if depth <= 0 {
            break;
        }
    }
    None
}

/// The value of the first `key = value;` line in `block`, without the semicolon and quotes (`TryReadAssignedValue`).
pub(crate) fn assigned_value(block: &str, key: &str) -> Option<String> {
    let prefix = format!("{key} = ");
    block
        .split('\n')
        .map(str::trim)
        .find_map(|line| line.strip_prefix(&prefix))
        .map(|v| {
            v.trim()
                .trim_end_matches(';')
                .trim()
                .trim_matches('"')
                .to_string()
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SPACES: &str = r#"{
    SpacesDisplayConfiguration =     {
        "Management Data" =         {
            Monitors =             (
                                {
                    "Current Space" =                     {
                        Collapsed = 0;
                        ManagedSpaceID = 4;
                        id64 = 4;
                        type = 0;
                        uuid = "8B1E7D52-4A1C-4F1E-9C1B-2D7F3E1A6C55";
                        wsid = 4;
                    };
                    "Display Identifier" = Main;
                    Spaces =                     (
                                                {
                            uuid = "";
                        }
                    );
                }
            );
        };
    };
}"#;

    const DESKTOP: &str = r#"{
    "1D0C8F0A-0000-0000-0000-000000000000" =     {
        default =         {
            ImageFilePath = "/System/Library/Desktop Pictures/Other.heic";
            Placement = Tile;
        };
    };
    "8B1E7D52-4A1C-4F1E-9C1B-2D7F3E1A6C55" =     {
        37D8832A-2D66-02CA-B9F7-8F30A301B230 =         {
            ImageFilePath = "/Users/u/Pictures/display2.png";
            Placement = Center;
        };
        default =         {
            BackgroundColor =             (
                "0.2",
                "0.2",
                "0.2"
            );
            ImageFilePath = "/Users/u/Pictures/wall.jpg";
            NewImageFilePath = "/Users/u/Pictures/wall.jpg";
            NoImage = 0;
            Placement = FitToScreen;
            ImageScaling = proportionallyUpOrDown;
        };
    };
    spaces =     {
    };
}"#;

    #[test]
    fn the_current_space_uuid_is_the_first_after_current_space() {
        assert_eq!(
            current_space_uuid(SPACES).as_deref(),
            Some("8B1E7D52-4A1C-4F1E-9C1B-2D7F3E1A6C55")
        );
        assert_eq!(
            current_space_uuid("\"Current Space\" = {\nuuid = \"\";\n}").as_deref(),
            Some("")
        );
        assert_eq!(current_space_uuid("uuid = \"ABC\";"), None);
    }

    #[test]
    fn the_default_block_of_the_space_holds_its_placement() {
        // Indented as `defaults` prints it, with `default` after another display's block.
        let block =
            desktop_settings_block(DESKTOP, "8B1E7D52-4A1C-4F1E-9C1B-2D7F3E1A6C55").unwrap();
        assert!(block.starts_with("default =         {\n"), "{block}");
        assert_eq!(
            assigned_value(&block, "Placement").as_deref(),
            Some("FitToScreen")
        );
        assert_eq!(
            assigned_value(&block, "ImageFilePath").as_deref(),
            Some("/Users/u/Pictures/wall.jpg")
        );
        assert_eq!(
            assigned_value(&block, "ImageScaling").as_deref(),
            Some("proportionallyUpOrDown")
        );
        assert!(!block.contains("display2"));
        // ShareX's own spelling, without the padding, and an unquoted key are found too.
        assert!(
            desktop_settings_block(
                "{\n\"X\" = {\ndefault = {\nPlacement = Tile;\n};\n};\n}",
                "X"
            )
            .is_some_and(|b| b.contains("Placement = Tile;"))
        );
        let unquoted = DESKTOP.replace(
            "\"8B1E7D52-4A1C-4F1E-9C1B-2D7F3E1A6C55\"",
            "8B1E7D52-4A1C-4F1E-9C1B-2D7F3E1A6C55",
        );
        assert_eq!(
            desktop_settings_block(&unquoted, "8B1E7D52-4A1C-4F1E-9C1B-2D7F3E1A6C55"),
            Some(block)
        );
        // A key that only starts with the UUID is another entry.
        assert_eq!(
            desktop_settings_block("{\nX2 = {\ndefault = {\nPlacement = Tile;\n};\n};\n}", "X"),
            None
        );
        assert_eq!(desktop_settings_block(DESKTOP, "missing"), None);
        // A space without a default block.
        assert_eq!(
            desktop_settings_block(
                "{\n\"X\" = {\nother = {\nPlacement = Tile;\n};\n};\n\"Y\" = {\ndefault = {\n};\n};\n}",
                "X"
            ),
            None
        );
    }

    #[test]
    fn the_placement_wins_over_the_scaling() {
        use WallpaperLayout::*;
        assert_eq!(map_layout(Some("Center"), Some("proportionally")), Center);
        assert_eq!(map_layout(Some("Tile"), None), Tile);
        assert_eq!(map_layout(Some("StretchToFillScreen"), None), Stretch);
        assert_eq!(map_layout(Some("FitToScreen"), None), Fit);
        assert_eq!(map_layout(Some("FillScreen"), Some("none")), Fill);
        assert_eq!(map_layout(Some("Other"), Some("none")), Center);
        assert_eq!(map_layout(None, Some("proportionallyDown")), Fit);
        assert_eq!(map_layout(None, Some("axesIndependently")), Stretch);
        assert_eq!(map_layout(None, Some("proportionallyUpOrDown")), Fill);
        assert_eq!(map_layout(None, None), Fill);
    }
}
