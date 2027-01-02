//! Indexed history queries without materializing the database on load.

use std::path::Path;

use anyhow::Result;
use chrono::NaiveDate;
use rusqlite::{OptionalExtension, params, params_from_iter, types::Value};

use crate::{HISTORY_COLUMNS, History, HistoryItem, Wildcard, read_item};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MediaFilter {
    #[default]
    All,
    Images,
    VideosAndGifs,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AdvancedHistoryQuery {
    pub url: String,
    pub kind: String,
    pub host: String,
    pub from_date: Option<NaiveDate>,
    pub to_date: Option<NaiveDate>,
    pub hide_missing_files: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryPageQuery {
    pub search: String,
    pub media: MediaFilter,
    pub favorites_only: bool,
    pub uploaded_only: bool,
    pub advanced: AdvancedHistoryQuery,
    /// Pages run from the oldest row to the newest, instead of newest first.
    pub oldest_first: bool,
    pub limit: usize,
    pub offset: usize,
}

impl Default for HistoryPageQuery {
    fn default() -> Self {
        Self {
            search: String::new(),
            media: MediaFilter::All,
            favorites_only: false,
            uploaded_only: false,
            advanced: AdvancedHistoryQuery::default(),
            oldest_first: false,
            limit: 60,
            offset: 0,
        }
    }
}

#[derive(Debug, Default)]
pub struct HistoryPage {
    pub items: Vec<HistoryItem>,
    pub total: usize,
}

#[derive(Debug)]
pub struct DeleteFileOutcome {
    pub entry_removed: bool,
    pub file_removed: bool,
}

const SEARCH_FIELDS: &[&str] = &[
    "FileName",
    "FilePath",
    "URL",
    "ShortenedURL",
    "Host",
    "Tags",
];
const IMAGES: &[&str] = &["jpg", "jpeg", "png", "bmp", "ico", "webp"];
const VIDEOS: &[&str] = &[
    "gif", "mp4", "webm", "mkv", "avi", "vob", "ogv", "ogg", "mov", "qt", "wmv", "m4p", "m4v",
    "mpg", "mp2", "mpeg", "mpe", "mpv", "m2v", "flv", "f4v",
];

fn like(text: &str) -> String {
    format!(
        "%{}%",
        text.replace('\\', "\\\\")
            .replace('%', "\\%")
            .replace('_', "\\_")
    )
}

impl HistoryPageQuery {
    fn sql_filters(&self, wildcard: bool) -> (String, Vec<Value>) {
        let mut clauses = Vec::new();
        let mut values = Vec::new();
        if self.favorites_only {
            clauses.push(
                "json_type(CASE WHEN json_valid(Tags) THEN Tags END, '$.Favorite') IS NOT NULL"
                    .into(),
            );
        }
        if self.uploaded_only {
            clauses.push(
                "(NULLIF(TRIM(URL), '') IS NOT NULL OR NULLIF(TRIM(ShortenedURL), '') IS NOT NULL)"
                    .into(),
            );
        }
        let file = "LOWER(COALESCE(NULLIF(FileName, ''), FilePath, ''))";
        let extension_matches = |exts: &[&str]| {
            exts.iter()
                .map(|ext| format!("{file} LIKE '%.{ext}'"))
                .collect::<Vec<_>>()
                .join(" OR ")
        };
        match self.media {
            MediaFilter::All => {}
            MediaFilter::Images => clauses.push(format!(
                "(({file} NOT LIKE '%.gif' AND Type = 'Image' COLLATE NOCASE) OR {})",
                extension_matches(IMAGES)
            )),
            MediaFilter::VideosAndGifs => clauses.push(format!(
                "(Type = 'Video' COLLATE NOCASE OR {})",
                extension_matches(VIDEOS)
            )),
        }
        let advanced = &self.advanced;
        if !advanced.kind.trim().is_empty() {
            clauses.push("Type = ? COLLATE NOCASE".into());
            values.push(advanced.kind.trim().to_owned().into());
        }
        for (column, needle) in [("Host", &advanced.host), ("URL", &advanced.url)] {
            if !needle.trim().is_empty() {
                clauses.push(format!("{column} LIKE ? ESCAPE '\\'"));
                values.push(like(needle.trim()).into());
            }
        }
        if let Some(date) = advanced.from_date {
            clauses.push("DateTime >= ?".into());
            values.push(date.to_string().into());
        }
        if let Some(date) = advanced.to_date.and_then(|date| date.succ_opt()) {
            clauses.push("DateTime < ?".into());
            values.push(date.to_string().into());
        }
        if !wildcard && !self.search.trim().is_empty() {
            let matches = SEARCH_FIELDS
                .iter()
                .map(|column| format!("{column} LIKE ? ESCAPE '\\'"))
                .collect::<Vec<_>>()
                .join(" OR ");
            clauses.push(format!("({matches})"));
            values.extend(
                SEARCH_FIELDS
                    .iter()
                    .map(|_| Value::from(like(self.search.trim()))),
            );
        }
        let filter = if clauses.is_empty() {
            String::new()
        } else {
            format!(" WHERE {}", clauses.join(" AND "))
        };
        (filter, values)
    }
}

impl History {
    pub fn query_page(&self, query: &HistoryPageQuery) -> Result<HistoryPage> {
        let wildcard = query.search.contains(['*', '?']);
        let (filter, mut params) = query.sql_filters(wildcard);
        let order = if query.oldest_first { "ASC" } else { "DESC" };
        let select = format!(
            "SELECT {HISTORY_COLUMNS} FROM History{filter} ORDER BY DateTime {order}, Id {order}"
        );
        // A single read transaction keeps COUNT and the page consistent when another process writes.
        let tx = self.connection.unchecked_transaction()?;
        let page = if wildcard || query.advanced.hide_missing_files {
            let wildcard = wildcard.then(|| Wildcard::new(query.search.trim()));
            let mut statement = tx.prepare(&select)?;
            let mut page = HistoryPage::default();
            for row in statement.query_map(params_from_iter(&params), read_item)? {
                let item = row?;
                let fields = [
                    &item.file_name,
                    &item.file_path,
                    &item.url,
                    &item.shortened_url,
                    &item.host,
                ];
                if wildcard.as_ref().is_some_and(|pattern| {
                    !fields
                        .into_iter()
                        .chain(item.tags.values().filter_map(Option::as_ref))
                        .any(|value| pattern.is_match(value))
                }) || (query.advanced.hide_missing_files && item.file_missing())
                {
                    continue;
                }
                if page.total >= query.offset && page.items.len() < query.limit {
                    page.items.push(item);
                }
                page.total += 1;
            }
            page
        } else {
            let total = tx.query_row(
                &format!("SELECT COUNT(*) FROM History{filter}"),
                params_from_iter(&params),
                |row| row.get::<_, i64>(0),
            )?;
            params.extend([
                Value::from(i64::try_from(query.limit).unwrap_or(i64::MAX)),
                Value::from(i64::try_from(query.offset).unwrap_or(i64::MAX)),
            ]);
            let mut statement = tx.prepare(&format!("{select} LIMIT ? OFFSET ?"))?;
            let items = statement
                .query_map(params_from_iter(&params), read_item)?
                .collect::<rusqlite::Result<_>>()?;
            HistoryPage {
                total: usize::try_from(total)?,
                items,
            }
        };
        tx.commit()?;
        Ok(page)
    }

    pub fn get(&self, id: i64) -> Result<Option<HistoryItem>> {
        Ok(self
            .connection
            .query_row(
                &format!("SELECT {HISTORY_COLUMNS} FROM History WHERE Id = ?"),
                [id],
                read_item,
            )
            .optional()?)
    }

    pub fn count(&self) -> Result<usize> {
        Ok(usize::try_from(self.connection.query_row(
            "SELECT COUNT(*) FROM History",
            [],
            |row| row.get::<_, i64>(0),
        )?)?)
    }

    pub fn toggle_favorite(&mut self, id: i64) -> Result<bool> {
        let tx = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let item = tx
            .query_row(
                &format!("SELECT {HISTORY_COLUMNS} FROM History WHERE Id = ?"),
                [id],
                read_item,
            )
            .optional()?;
        let Some(mut item) = item else {
            return Ok(false);
        };
        item.set_favorite(!item.favorite());
        tx.execute(
            "UPDATE History SET Tags = ? WHERE Id = ?",
            params![Self::values(&item)[9], id],
        )?;
        tx.commit()?;
        Ok(item.favorite())
    }

    /// Stores OCR text on a row, updating only its tags, so an upload result
    /// or favorite change landing at the same time is not overwritten.
    /// Returns false when the row is already gone.
    pub fn update_ocr_text(&mut self, id: i64, text: &str) -> Result<bool> {
        let tx = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let item = tx
            .query_row(
                &format!("SELECT {HISTORY_COLUMNS} FROM History WHERE Id = ?"),
                [id],
                read_item,
            )
            .optional()?;
        let Some(mut item) = item else {
            return Ok(false);
        };
        item.set_ocr_text(text);
        tx.execute(
            "UPDATE History SET Tags = ? WHERE Id = ?",
            params![Self::values(&item)[9], id],
        )?;
        tx.commit()?;
        Ok(true)
    }

    pub fn delete_entry(&mut self, id: i64) -> Result<bool> {
        Ok(self
            .connection
            .execute("DELETE FROM History WHERE Id = ?", [id])?
            != 0)
    }

    /// Removes records and returns their actual database values in a single transaction for undo.
    pub fn take_items(&mut self, ids: &[i64]) -> Result<Vec<HistoryItem>> {
        let tx = self.connection.transaction()?;
        let mut removed = Vec::with_capacity(ids.len());
        {
            let mut statement = tx.prepare(&format!("DELETE FROM History WHERE Id = ? RETURNING {HISTORY_COLUMNS}"))?;
            for id in ids {
                if let Some(item) = statement.query_row([id], read_item).optional()? {
                    removed.push(item);
                }
            }
        }
        tx.commit()?;
        Ok(removed)
    }

    pub fn delete_entry_and_file(&mut self, id: i64) -> Result<DeleteFileOutcome> {
        let mut file_removed = false;
        if let Some(item) = self.get(id)?
            && !item.file_path.is_empty()
        {
            match std::fs::remove_file(Path::new(&item.file_path)) {
                Ok(()) => file_removed = true,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(error.into()),
            }
        }
        Ok(DeleteFileOutcome {
            entry_removed: self.delete_entry(id)?,
            file_removed,
        })
    }

    pub fn restore_items(&mut self, items: &[HistoryItem]) -> Result<Vec<HistoryItem>> {
        let tx = self.connection.transaction()?;
        let mut restored = Vec::with_capacity(items.len());
        for item in items {
            let v = Self::values(item);
            let original_id = (item.id > 0).then_some(item.id);
            let id = match original_id {
                Some(id)
                    if tx
                        .query_row("SELECT 1 FROM History WHERE Id = ?", [id], |r| {
                            r.get::<_, i32>(0)
                        })
                        .optional()?
                        .is_none() =>
                {
                    Some(id)
                }
                _ => None,
            };
            tx.execute(
                "INSERT INTO History (Id, FileName, FilePath, DateTime, Type, Host, URL, ThumbnailURL, DeletionURL, ShortenedURL, Tags)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
                params![id, v[0], v[1], v[2], v[3], v[4], v[5], v[6], v[7], v[8], v[9]],
            )?;
            restored.push(HistoryItem {
                id: tx.last_insert_rowid(),
                ..item.clone()
            });
        }
        tx.commit()?;
        Ok(restored)
    }

    pub fn distinct_hosts_and_types(&self) -> Result<(Vec<String>, Vec<String>)> {
        let distinct = |column| -> Result<Vec<String>> {
            let mut stmt = self.connection.prepare(&format!(
                "SELECT DISTINCT {column} COLLATE NOCASE FROM History WHERE TRIM({column}) <> '' ORDER BY {column} COLLATE NOCASE"
            ))?;
            Ok(stmt
                .query_map([], |row| row.get(0))?
                .collect::<rusqlite::Result<_>>()?)
        };
        Ok((distinct("Host")?, distinct("Type")?))
    }

    /// Updates only upload fields, preserving tags and edits made while an upload was running.
    pub fn update_upload_result(&mut self, item: &HistoryItem) -> Result<()> {
        self.connection.execute(
            "UPDATE History SET URL = ?, ShortenedURL = ?, ThumbnailURL = ?, DeletionURL = ?, Host = ? WHERE Id = ?",
            params![item.url, item.shortened_url, item.thumbnail_url, item.deletion_url, item.host, item.id],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::DateTime;
    use std::time::{Duration, Instant};

    #[test]
    fn indexed_first_page_of_ten_thousand_rows() {
        let path = std::env::temp_dir().join(format!(
            "sharex-history-paging-benchmark-{}.db",
            std::process::id()
        ));
        let mut history = History::open(&path).unwrap();
        let mode: String = history
            .connection
            .query_row("PRAGMA journal_mode", [], |row| row.get(0))
            .unwrap();
        assert_eq!(mode, "wal");
        let date = DateTime::parse_from_rfc3339("2026-02-03T04:05:06+00:00").unwrap();
        let mut rows: Vec<_> = (0..10_000)
            .map(|index| HistoryItem {
                file_name: format!("capture-{index}.png"),
                date_time: Some(date),
                ..Default::default()
            })
            .collect();
        history.append(&mut rows).unwrap();
        let plan: String = history.connection.query_row(
            "EXPLAIN QUERY PLAN SELECT * FROM History ORDER BY DateTime DESC, Id DESC LIMIT 60 OFFSET 0",
            [], |row| row.get(3),
        ).unwrap();
        assert!(plan.contains("idx_history_datetime_id"), "{plan}");
        let mut times = Vec::new();
        for _ in 0..21 {
            let start = Instant::now();
            let page = history.query_page(&HistoryPageQuery::default()).unwrap();
            times.push(start.elapsed());
            assert_eq!(page.total, 10_000);
            assert_eq!(page.items.len(), 60);
            assert_eq!(page.items.first().unwrap().id, 10_000);
            assert_eq!(page.items.last().unwrap().id, 9_941);
        }
        times.sort_unstable();
        let median = times[times.len() / 2];
        eprintln!(
            "10,000 rows, warm on-disk first page of 60 (including count), median {median:?}"
        );
        // Leave headroom for shared debug-build runners. The index-plan assertion catches a sort regression.
        assert!(median < Duration::from_millis(50));
        let page = history
            .query_page(&HistoryPageQuery {
                offset: 60,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(page.items[0].id, 9_940);
        let page = history
            .query_page(&HistoryPageQuery {
                oldest_first: true,
                offset: 60,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(page.items[0].id, 61);
        assert_eq!(page.items[59].id, 120);
        drop(history);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn upload_updates_the_real_row_without_replacing_its_tags() {
        let mut history = History::open(Path::new(":memory:")).unwrap();
        let mut item = HistoryItem {
            file_name: "capture.png".into(),
            ..Default::default()
        };
        item.set_favorite(true);
        history.append(std::slice::from_mut(&mut item)).unwrap();
        let upload = HistoryItem {
            id: item.id,
            url: "https://example.com/capture.png".into(),
            shortened_url: "https://example.com/s".into(),
            thumbnail_url: "https://example.com/thumb".into(),
            deletion_url: "https://example.com/remove".into(),
            host: "Example".into(),
            ..Default::default()
        };
        history.update_upload_result(&upload).unwrap();
        let page = history
            .query_page(&HistoryPageQuery {
                uploaded_only: true,
                favorites_only: true,
                ..Default::default()
            })
            .unwrap();
        let saved = &page.items[0];
        assert_eq!((saved.id, &saved.file_name), (item.id, &item.file_name));
        assert_eq!(saved.url, upload.url);
        assert_eq!(saved.shortened_url, upload.shortened_url);
        assert_eq!(saved.thumbnail_url, upload.thumbnail_url);
        assert_eq!(saved.deletion_url, upload.deletion_url);
        assert_eq!(saved.host, upload.host);
    }

    #[test]
    fn ocr_text_update_keeps_upload_fields_and_other_tags() {
        let mut history = History::open(Path::new(":memory:")).unwrap();
        let mut item = HistoryItem {
            file_name: "capture.png".into(),
            url: "https://example.com/capture.png".into(),
            host: "Example".into(),
            ..Default::default()
        };
        item.set_favorite(true);
        history.append(std::slice::from_mut(&mut item)).unwrap();
        assert!(history.update_ocr_text(item.id, "hello history").unwrap());
        assert!(!history.update_ocr_text(item.id + 1, "gone").unwrap());
        let saved = history.get(item.id).unwrap().unwrap();
        assert_eq!(saved.ocr_text(), Some("hello history"));
        assert!(saved.favorite());
        assert_eq!(saved.url, item.url);
        assert_eq!(saved.host, item.host);
        assert_eq!(saved.file_name, item.file_name);
    }

    #[test]
    fn filters_and_undo_work_with_legacy_tags_and_sql_wildcards() {
        let mut history = History::open(Path::new(":memory:")).unwrap();
        let date = DateTime::parse_from_rfc3339("2026-02-03T04:05:06+00:00").unwrap();
        let mut rows = [
            HistoryItem {
                file_name: "clip_%1.gif".into(),
                url: "https://media.example/a".into(),
                host: "Example".into(),
                kind: "Image".into(),
                date_time: Some(date),
                file_path: "/missing/sharex-paging/clip.gif".into(),
                ..Default::default()
            },
            HistoryItem {
                file_name: "clipXY1.png".into(),
                date_time: Some(date),
                ..Default::default()
            },
        ];
        rows[0].set_favorite(true);
        rows[0].set_ocr_text("A scanner");
        history.append(&mut rows).unwrap();
        let mut query = HistoryPageQuery {
            search: "_%1".into(),
            media: MediaFilter::VideosAndGifs,
            favorites_only: true,
            uploaded_only: true,
            advanced: AdvancedHistoryQuery {
                from_date: Some(date.date_naive()),
                to_date: Some(date.date_naive()),
                url: "media.example".into(),
                kind: "image".into(),
                host: "exam".into(),
                ..Default::default()
            },
            ..Default::default()
        };
        for search in ["_%1", "a scann?r", "clip*gif"] {
            query.search = search.into();
            let page = history.query_page(&query).unwrap();
            assert_eq!(page.items, [rows[0].clone()]);
            assert_eq!(page.total, 1);
        }
        query.advanced.hide_missing_files = true;
        assert_eq!(history.query_page(&query).unwrap().total, 0);
        assert!(history.delete_entry(rows[0].id).unwrap());
        assert_eq!(history.restore_items(&rows[..1]).unwrap(), rows[..1]);
        assert_ne!(history.restore_items(&rows[..1]).unwrap()[0].id, rows[0].id);
        assert_eq!(
            history.get(rows[0].id).unwrap().unwrap().ocr_text(),
            Some("A scanner")
        );
        assert_eq!(
            history.distinct_hosts_and_types().unwrap(),
            (vec!["Example".into()], vec!["Image".into()])
        );
    }
}
