//! Recent tasks (`RecentTaskManager`, `RecentTask`) kept between runs in `ApplicationConfig.other["RecentTasks"]`
//! and displayed in the main window and tray menu (`Recent items`).

use chrono::{DateTime, Local, NaiveDateTime, TimeZone, Timelike};
use serde_json::{Value, json};
use sharex_core::{
    TaskStatus,
    files::{is_image_file, is_text_file, is_video_file},
    settings::ApplicationConfig,
};
use sharex_icons::app as i;
use std::path::PathBuf;

const KEY: &str = "RecentTasks";

/// One entry in ShareX's persisted `RecentTasks` list.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RecentTask {
    pub file_path: String,
    pub url: String,
    pub thumbnail_url: String,
    pub deletion_url: String,
    pub shortened_url: String,
    /// `Time`, formatted with 7 fraction digits and offset as Json.NET writes local `DateTime`.
    pub time: String,
}

impl RecentTask {
    /// `ToString`: the shortened URL, else the URL, else the file path.
    pub fn text(&self) -> &str {
        [&self.shortened_url, &self.url, &self.file_path]
            .into_iter()
            .find(|s| !s.is_empty())
            .map_or("", String::as_str)
    }

    /// `FileName`: the last segment of the file path, else of the URL.
    pub fn file_name(&self) -> String {
        let text = if !self.file_path.is_empty() {
            &self.file_path
        } else {
            &self.url
        };
        let pos = text.rfind('\\').or_else(|| text.rfind('/'));
        pos.map_or_else(|| text.clone(), |p| text[p + 1..].to_string())
    }

    /// `TrayMenuText`: `[HH:mm:ss] ` and the text, truncated to its last 47 chars after `...` if longer than 50.
    pub fn tray_menu_text(&self) -> String {
        self.tray_menu_text_in(&Local)
    }

    /// [`Self::tray_menu_text`] in the timezone `tz`.
    pub fn tray_menu_text_in<Tz: TimeZone>(&self, tz: &Tz) -> String {
        let text = self.text();
        let count = text.chars().count();
        let truncated = if count > 50 {
            format!("...{}", text.chars().skip(count - 47).collect::<String>())
        } else {
            text.to_string()
        };
        let time = time_in(&self.time, tz)
            .map(|t| t.format("%H:%M:%S").to_string())
            .unwrap_or_default();
        format!("[{time}] {truncated}")
    }

    pub fn to_json(&self) -> Value {
        let opt = |s: &str| {
            if s.is_empty() {
                Value::Null
            } else {
                Value::String(s.to_string())
            }
        };
        let file_name = self.file_name();
        json!({
            "FilePath": opt(&self.file_path),
            "FileName": opt(&file_name),
            "URL": opt(&self.url),
            "ThumbnailURL": opt(&self.thumbnail_url),
            "DeletionURL": opt(&self.deletion_url),
            "ShortenedURL": opt(&self.shortened_url),
            "Time": self.time,
            "TrayMenuText": self.tray_menu_text(),
        })
    }

    pub fn from_json(v: &Value) -> Option<RecentTask> {
        let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
        v.is_object().then(|| RecentTask {
            file_path: s("FilePath"),
            url: s("URL"),
            thumbnail_url: s("ThumbnailURL"),
            deletion_url: s("DeletionURL"),
            shortened_url: s("ShortenedURL"),
            time: s("Time"),
        })
    }

    /// `GetRecentTaskIcon` glyph key.
    #[allow(dead_code)]
    pub fn icon(&self) -> &'static str {
        let path = std::path::Path::new(&self.file_path);
        if !self.shortened_url.is_empty() || !self.url.is_empty() {
            i::LINK
        } else if is_video_file(path) {
            i::FILE_VIDEO
        } else if is_text_file(path) {
            i::FILE_TEXT
        } else if is_image_file(path) {
            i::FILE_IMAGE
        } else {
            i::FILE
        }
    }

    /// Opens the shortened URL, else the URL, else the local file.
    pub fn open(&self) {
        if !self.shortened_url.is_empty() {
            sharex_core::shell::open_url(&self.shortened_url);
        } else if !self.url.is_empty() {
            sharex_core::shell::open_url(&self.url);
        } else if !self.file_path.is_empty() {
            sharex_core::shell::open_path(std::path::Path::new(&self.file_path));
        }
    }

    /// Converts a saved `RecentTask` to a `History` `CaptureEntry` for startup display.
    pub fn to_history_entry(&self, id: u64) -> crate::store::CaptureEntry {
        let file_path = (!self.file_path.is_empty()).then(|| PathBuf::from(&self.file_path));
        let kind = if file_path.as_deref().is_some_and(is_image_file) {
            sharex_uploaders::DataKind::Image
        } else {
            sharex_uploaders::DataKind::File
        };
        let opt = |s: &str| (!s.is_empty()).then(|| s.to_string());
        let started = DateTime::parse_from_rfc3339(&self.time)
            .map(|t| t.with_timezone(&Local))
            .unwrap_or_else(|_| Local::now());
        let label = self.file_name();
        crate::store::CaptureEntry {
            id,
            label: if label.is_empty() {
                self.text().to_owned()
            } else {
                label
            },
            dimensions: String::new(),
            status: sharex_l10n::tr(sharex_l10n::main::TaskListView_History).to_owned(),
            task_status: TaskStatus::History,
            path: (!self.file_path.is_empty()).then(|| self.file_path.clone()),
            url: opt(&self.url),
            shortened_url: opt(&self.shortened_url),
            thumbnail_url: opt(&self.thumbnail_url),
            deletion_url: opt(&self.deletion_url),
            thumbnail_file: None,
            error: None,
            host: String::new(),
            data_kind: kind,
            started,
            progress: None,
            upload_cancel: None,
            downloading: false,
            upload_result: None,
            image_preview: None,
        }
    }
}

fn time_in<Tz: TimeZone>(time: &str, tz: &Tz) -> Option<NaiveDateTime> {
    match DateTime::parse_from_rfc3339(time) {
        Ok(t) => Some(t.with_timezone(tz).naive_local()),
        Err(_) => NaiveDateTime::parse_from_str(time, "%Y-%m-%dT%H:%M:%S%.f").ok(),
    }
}

/// Formats `t` with 7 fraction digits and timezone offset as Json.NET writes local `DateTime`.
pub fn json_time<Tz: TimeZone>(t: DateTime<Tz>) -> String
where
    Tz::Offset: std::fmt::Display,
{
    format!(
        "{}.{:07}{}",
        t.format("%Y-%m-%dT%H:%M:%S"),
        t.nanosecond() % 1_000_000_000 / 100,
        t.format("%:z")
    )
}

pub fn max_count(config: &ApplicationConfig) -> usize {
    config.recent_tasks_max_count.clamp(1, 100) as usize
}

pub fn load_from_config(config: &ApplicationConfig) -> Vec<RecentTask> {
    let max = max_count(config);
    config
        .other
        .get(KEY)
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(RecentTask::from_json).take(max).collect())
        .unwrap_or_default()
}

/// The settings behind the tray menu's `Recent items` submenu, held in the store so that the menu is rebuilt
/// when one changes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TrayRecentSettings {
    pub save: bool,
    pub show: bool,
    pub most_recent_first: bool,
}

impl From<&ApplicationConfig> for TrayRecentSettings {
    fn from(config: &ApplicationConfig) -> Self {
        Self {
            save: config.recent_tasks_save,
            show: config.recent_tasks_show_in_tray_menu,
            most_recent_first: config.recent_tasks_tray_menu_most_recent_first,
        }
    }
}

/// The recent tasks shown in the tray menu, in menu order. C# shows the
/// `Recent items` submenu only when `RecentTasksSave` and
/// `RecentTasksShowInTrayMenu` are both on, and reverses the list only when
/// `RecentTasksTrayMenuMostRecentFirst` is on.
pub fn for_tray_menu(tasks: Vec<RecentTask>, settings: TrayRecentSettings) -> Vec<RecentTask> {
    if !settings.save || !settings.show {
        return Vec::new();
    }
    if settings.most_recent_first {
        tasks.into_iter().rev().collect()
    } else {
        tasks
    }
}

pub fn save_to_config(tasks: &[RecentTask], config: &mut ApplicationConfig) {
    let value = if config.recent_tasks_save {
        Value::Array(tasks.iter().map(RecentTask::to_json).collect())
    } else {
        Value::Null
    };
    config.other.insert(KEY.into(), value);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task(path: &str, url: &str) -> RecentTask {
        RecentTask {
            file_path: path.into(),
            url: url.into(),
            time: "2026-12-02T14:05:06.1234567+01:00".into(),
            ..Default::default()
        }
    }

    fn plus_one() -> chrono::FixedOffset {
        chrono::FixedOffset::east_opt(3600).unwrap()
    }

    #[test]
    fn recent_task_formatting_matches_csharp() {
        let t = task(r"C:\Shots\a.png", "https://i.example/a.png");
        assert_eq!(t.text(), "https://i.example/a.png");
        assert_eq!(t.file_name(), "a.png");
        assert_eq!(
            t.tray_menu_text_in(&plus_one()),
            "[14:05:06] https://i.example/a.png"
        );
        let t = RecentTask {
            shortened_url: "https://s.example/x".into(),
            ..t
        };
        assert_eq!(t.text(), "https://s.example/x");
        let long = task(&format!("C:/Shots/{}", "x".repeat(60)), "");
        assert_eq!(
            long.tray_menu_text_in(&plus_one()),
            format!("[14:05:06] ...{}", &long.file_path[long.file_path.len() - 47..])
        );
        assert_eq!(
            task("", "https://e.example/dir/file.txt").file_name(),
            "file.txt"
        );
        assert_eq!(task(r"C:\Shots\a.png", "").icon(), i::FILE_IMAGE);
        assert_eq!(
            task(r"C:\Shots\a.png", "https://i.example/a.png").icon(),
            i::LINK
        );
    }

    #[test]
    fn tray_menu_recent_tasks_follow_the_settings() {
        let tasks = vec![task("a.png", ""), task("b.png", "")];
        let paths = |list: Vec<RecentTask>| {
            list.into_iter().map(|t| t.file_path).collect::<Vec<_>>()
        };

        // Defaults: saving is off, so the tray menu shows no recent items.
        let mut settings = TrayRecentSettings::from(&ApplicationConfig::default());
        assert!(for_tray_menu(tasks.clone(), settings).is_empty());

        settings.save = true;
        settings.show = false;
        assert!(for_tray_menu(tasks.clone(), settings).is_empty());

        settings.show = true;
        settings.most_recent_first = false;
        assert_eq!(paths(for_tray_menu(tasks.clone(), settings)), ["a.png", "b.png"]);

        settings.most_recent_first = true;
        assert_eq!(paths(for_tray_menu(tasks, settings)), ["b.png", "a.png"]);
    }

    #[test]
    fn recent_task_time_and_json_roundtrip() {
        let t = RecentTask {
            url: "https://i.example/a.png".into(),
            time: "2025-03-04T13:00:07Z".into(),
            ..Default::default()
        };
        let plus_two = chrono::FixedOffset::east_opt(2 * 3600).unwrap();
        assert_eq!(
            t.tray_menu_text_in(&plus_two),
            "[15:00:07] https://i.example/a.png"
        );
        assert_eq!(
            t.tray_menu_text_in(&chrono::Utc),
            "[13:00:07] https://i.example/a.png"
        );

        let now = json_time(Local::now());
        assert_eq!(
            now.split('.')
                .nth(1)
                .unwrap()
                .chars()
                .take_while(char::is_ascii_digit)
                .count(),
            7
        );

        let sample = task(r"C:\Shots\a.png", "");
        let v = sample.to_json();
        let mut keys: Vec<&str> = v.as_object().unwrap().keys().map(String::as_str).collect();
        keys.sort();
        assert_eq!(
            keys,
            [
                "DeletionURL",
                "FileName",
                "FilePath",
                "ShortenedURL",
                "ThumbnailURL",
                "Time",
                "TrayMenuText",
                "URL"
            ]
        );
        assert_eq!(v["URL"], Value::Null);
        assert_eq!(RecentTask::from_json(&v), Some(sample));
    }
}
