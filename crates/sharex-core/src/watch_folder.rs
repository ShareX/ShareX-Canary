//! Watch folders (`ShareX.WatchFolder`, `WatchFolderSettings`, `WatchFolderDuplicateEventTimer`): the folders a task
//! watches, which files there count, and when a new file is complete enough to upload. The watcher itself is the
//! app's (`sharex-app/src/watch_folders.rs`).

use crate::FileExistAction;
use crate::external_program::null_as_empty;
use crate::task_helpers::unique_file_path;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

/// One watched folder (`WatchFolderSettings`), as ShareX writes it in the task settings' `WatchFolderList`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct WatchFolderSettings {
    #[serde(deserialize_with = "null_as_empty")]
    pub folder_path: String,
    #[serde(deserialize_with = "null_as_empty")]
    pub filter: String,
    #[serde(deserialize_with = "flag")]
    pub include_subdirectories: bool,
    #[serde(deserialize_with = "flag")]
    pub move_files_to_screenshots_folder: bool,
    #[serde(flatten)]
    pub other: Map<String, Value>,
}

fn flag<'de, D: serde::Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    Ok(matches!(Value::deserialize(d)?, Value::Bool(true)))
}

/// The folders in `WatchFolderList`; anything that isn't one is left out.
pub fn from_json(value: &Value) -> Vec<WatchFolderSettings> {
    value.as_array().map(|items| items.iter().filter(|v| v.is_object()).filter_map(|v| serde_json::from_value(v.clone()).ok()).collect()).unwrap_or_default()
}

impl WatchFolderSettings {
    /// The folder with its variables expanded (`FileHelpers.ExpandFolderVariables`).
    pub fn folder(&self) -> PathBuf {
        PathBuf::from(crate::paths::expand_folder_variables(&self.folder_path))
    }

    /// `FileSystemWatcher.Filter`: whether a created file's name counts. No filter (or `*.*`) takes every file.
    pub fn takes(&self, file_name: &str) -> bool {
        matches_filter(&self.filter, file_name, crate::sys::FILE_NAMES_IGNORE_CASE)
    }
}

/// .NET's `FileSystemName.MatchesSimpleExpression`, as `FileSystemWatcher` filters names: `*` any run and `?` one
/// character; `*.*` is `*`.
pub fn matches_filter(filter: &str, name: &str, ignore_case: bool) -> bool {
    let filter = filter.trim();
    if filter.is_empty() || filter == "*" || filter == "*.*" {
        return true;
    }
    let fold = |s: &str| -> Vec<char> { if ignore_case { s.to_lowercase().chars().collect() } else { s.chars().collect() } };
    let (p, n) = (fold(filter), fold(name));
    // Iterative wildcard matching with backtracking to the last `*`.
    let (mut pi, mut ni, mut star, mut mark) = (0, 0, None, 0);
    while ni < n.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == n[ni]) {
            pi += 1;
            ni += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = ni;
            pi += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ni = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

/// `WatchFolderDuplicateEventTimer`: a second created event for a path within a second of the last one is the same
/// file (and restarts the second).
#[derive(Default)]
pub struct DuplicateEvents {
    seen: Vec<(PathBuf, Instant)>,
}

impl DuplicateEvents {
    const EXPIRE: Duration = Duration::from_millis(1000);

    /// Whether `path` is new (and is now remembered), or a duplicate of one seen within the last second.
    pub fn is_new(&mut self, path: &Path, now: Instant) -> bool {
        self.seen.retain(|(_, at)| now.duration_since(*at) < Self::EXPIRE);
        if let Some(entry) = self.seen.iter_mut().find(|(p, _)| p == path) {
            entry.1 = now;
            return false;
        }
        self.seen.push((path.to_path_buf(), now));
        true
    }
}

/// `fileWatcher_Created`'s wait: after a second, every 250ms for up to five seconds, the file must be unlocked and
/// keep the same size above zero four times in a row. Whether it did (a file that never settles isn't uploaded).
/// `size` reads the size (`None` while locked); `sleep` waits.
pub fn wait_until_complete(mut size: impl FnMut() -> Option<u64>, mut sleep: impl FnMut(Duration)) -> bool {
    sleep(Duration::from_millis(1000));
    let mut elapsed = Duration::ZERO;
    let mut previous: Option<u64> = None;
    let mut stable = 0;
    loop {
        match size() {
            Some(current) => {
                if current > 0 && previous == Some(current) {
                    stable += 1;
                } else {
                    stable = 0;
                }
                previous = Some(current);
                if stable >= 4 {
                    return true;
                }
            }
            None => {
                previous = None;
                stable = 0;
            }
        }
        if elapsed >= Duration::from_millis(5000) {
            return false;
        }
        sleep(Duration::from_millis(250));
        elapsed += Duration::from_millis(250);
    }
}

/// The size of a file that isn't locked (`!IsFileLocked`, `GetFileSize`).
pub fn unlocked_size(path: &Path) -> Option<u64> {
    if crate::sys::is_file_locked(path) {
        return None;
    }
    std::fs::metadata(path).ok().map(|m| m.len())
}

/// Moves a watched file into `folder`, also to another volume, and returns where it is now. A file of the same name there
/// is replaced only when `action` says so; with `Ask`, which has nobody to ask, the moved file gets a new name. On
/// `Cancel` and when the move fails, the file stays where it is.
pub fn move_to_folder(file: &Path, folder: &Path, action: FileExistAction) -> PathBuf {
    // Each watched file is moved on a thread of its own: two of the same name must not both find it free.
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
    let run = || -> std::io::Result<PathBuf> {
        std::fs::create_dir_all(folder)?;
        // The same folder can have several paths, through a link for example.
        if let Some(parent) = file.parent()
            && parent.canonicalize()? == folder.canonicalize()?
        {
            return Ok(file.to_path_buf());
        }
        let wanted = folder.join(file.file_name().unwrap_or_default());
        let target = match action {
            FileExistAction::Overwrite => wanted,
            FileExistAction::Cancel if wanted.exists() => return Ok(file.to_path_buf()),
            _ => unique_file_path(&wanted),
        };
        // A plain rename, because a new file here starts the watcher again when `folder` is watched too.
        match std::fs::rename(file, &target) {
            Err(error) if error.kind() == std::io::ErrorKind::CrossesDevices => {
                std::fs::copy(file, &target)?;
                std::fs::remove_file(file)?;
            }
            renamed => renamed?,
        }
        Ok(target)
    };
    run().unwrap_or_else(|error| {
        log::warn!("cannot move {} to {}: {error}", file.display(), folder.display());
        file.to_path_buf()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_moved_file_replaces_another_only_when_asked_to() {
        let root = crate::test_support::temp_dir("watch-move");
        let (watched, shots) = (root.join("watched"), root.join("shots"));
        std::fs::create_dir_all(&watched).unwrap();
        let file = watched.join("a.png");
        let moved = |text: &str, action| {
            std::fs::write(&file, text).unwrap();
            move_to_folder(&file, &shots, action)
        };
        let read = |path: &Path| std::fs::read_to_string(path).unwrap();

        // The folder is made for the first file.
        assert_eq!(moved("1", FileExistAction::Cancel), shots.join("a.png"));
        assert!(!file.exists());
        assert_eq!(moved("2", FileExistAction::Ask), shots.join("a (2).png"));
        assert_eq!(moved("3", FileExistAction::UniqueName), shots.join("a (3).png"));
        assert_eq!(moved("4", FileExistAction::Cancel), file);
        assert_eq!((read(&file), read(&shots.join("a.png"))), ("4".into(), "1".into()));
        assert_eq!(moved("5", FileExistAction::Overwrite), shots.join("a.png"));
        assert_eq!((read(&shots.join("a.png")), read(&shots.join("a (2).png"))), ("5".into(), "2".into()));

        // A watched folder that is the screenshots folder keeps the file's name.
        std::fs::write(&file, "6").unwrap();
        assert_eq!(move_to_folder(&file, &watched, FileExistAction::UniqueName), file);
        assert_eq!(read(&file), "6");
        #[cfg(unix)]
        {
            let link = root.join("link");
            std::os::unix::fs::symlink(&watched, &link).unwrap();
            assert_eq!(move_to_folder(&file, &link, FileExistAction::UniqueName), file);
            // A broken link with the file's name does not stop the move.
            let linked = root.join("broken");
            std::fs::create_dir_all(&linked).unwrap();
            std::os::unix::fs::symlink(root.join("gone"), linked.join("a.png")).unwrap();
            assert_eq!(read(&move_to_folder(&file, &linked, FileExistAction::Ask)), "6");
            std::fs::write(&file, "6").unwrap();
        }

        // Another volume, where there is one.
        #[cfg(target_os = "linux")]
        if let Ok(other) = std::env::var("CARGO_MANIFEST_DIR") {
            let other = Path::new(&other).join(format!("../../target/watch-move-{}", std::process::id()));
            std::fs::create_dir_all(&other).unwrap();
            let target = move_to_folder(&file, &other, FileExistAction::Ask);
            assert_eq!((read(&target), file.exists()), ("6".into(), false));
            std::fs::remove_dir_all(&other).unwrap();
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn files_of_the_same_name_moved_at_once_are_all_kept() {
        const FILES: usize = 8;
        let root = crate::test_support::temp_dir("watch-move-at-once");
        for round in 0..50 {
            let shots = root.join(format!("shots-{round}"));
            let start = std::sync::Barrier::new(FILES);
            std::thread::scope(|scope| {
                for i in 0..FILES {
                    let (root, shots, start) = (&root, &shots, &start);
                    scope.spawn(move || {
                        let folder = root.join(format!("watched-{i}"));
                        std::fs::create_dir_all(&folder).unwrap();
                        let file = folder.join("a.png");
                        std::fs::write(&file, i.to_string()).unwrap();
                        start.wait();
                        let moved = move_to_folder(&file, shots, FileExistAction::Ask);
                        assert!(moved.starts_with(shots));
                    });
                }
            });
            let mut kept: Vec<_> = std::fs::read_dir(&shots).unwrap().map(|f| std::fs::read_to_string(f.unwrap().path()).unwrap()).collect();
            kept.sort();
            assert_eq!(kept, (0..FILES).map(|i| i.to_string()).collect::<Vec<_>>(), "round {round}");
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn filters_match_like_file_system_watcher() {
        assert!(matches_filter("", "a.png", true));
        assert!(matches_filter("*.*", "noext", true));
        assert!(matches_filter("*.png", "Shot.PNG", true));
        assert!(!matches_filter("*.png", "Shot.PNG", false));
        assert!(matches_filter("shot??.jpg", "shot01.jpg", true));
        assert!(!matches_filter("shot??.jpg", "shot1.jpg", true));
        assert!(matches_filter("*_final*", "a_final_b.txt", true));
        assert!(!matches_filter("*.png", "a.png.tmp", true));
    }

    #[test]
    fn a_second_event_within_a_second_is_a_duplicate() {
        let mut d = DuplicateEvents::default();
        let t = Instant::now();
        let p = Path::new("a.png");
        assert!(d.is_new(p, t));
        assert!(!d.is_new(p, t + Duration::from_millis(900)));
        // The duplicate restarted the second.
        assert!(!d.is_new(p, t + Duration::from_millis(1800)));
        assert!(d.is_new(p, t + Duration::from_millis(2900)));
        assert!(d.is_new(Path::new("b.png"), t));
    }

    #[test]
    fn a_file_is_complete_after_four_equal_sizes() {
        let sizes = [None, Some(10), Some(20), Some(20), Some(20), Some(20), Some(20)];
        let mut i = 0;
        let mut slept = Duration::ZERO;
        assert!(wait_until_complete(
            || {
                i += 1;
                sizes[(i - 1).min(sizes.len() - 1)]
            },
            |d| slept += d
        ));
        // Seven reads, six waits between them.
        assert_eq!(slept, Duration::from_millis(1000 + 250 * 6));
        // Empty or always locked: never.
        assert!(!wait_until_complete(|| Some(0), |_| {}));
        assert!(!wait_until_complete(|| None, |_| {}));
    }

    #[test]
    fn a_size_change_restarts_the_stability_count() {
        // Four readings at 10, then the file grows: only two readings at 20
        // before it keeps changing, so it never settles.
        let sizes = [10, 10, 10, 10, 20, 20, 30, 40, 50, 60, 70, 80, 90, 100, 110, 120, 130, 140, 150, 160, 170];
        let mut i = 0;
        assert!(!wait_until_complete(
            || {
                i += 1;
                Some(sizes[(i - 1).min(sizes.len() - 1)])
            },
            |_| {}
        ));
        // A lock in between also restarts the count.
        let sizes = [Some(10), Some(10), Some(10), Some(10), None, Some(10), Some(10), Some(20), Some(30), Some(40), Some(50), Some(60), Some(70), Some(80), Some(90), Some(100), Some(110), Some(120), Some(130), Some(140), Some(150)];
        let mut i = 0;
        assert!(!wait_until_complete(
            || {
                i += 1;
                sizes[(i - 1).min(sizes.len() - 1)]
            },
            |_| {}
        ));
    }

    #[test]
    fn settings_read_as_sharex_writes_them() {
        let json = serde_json::json!([{ "FolderPath": "%UserProfile%\\Desktop", "Filter": null, "IncludeSubdirectories": true, "MoveFilesToScreenshotsFolder": false }, 5]);
        let folders = from_json(&json);
        assert_eq!(folders.len(), 1);
        assert!(folders[0].include_subdirectories && folders[0].filter.is_empty());
        let f = WatchFolderSettings { folder_path: "C:\\in".into(), filter: "*.png".into(), ..Default::default() };
        assert!(f.takes("a.png") && !f.takes("a.jpg"));
    }
}
