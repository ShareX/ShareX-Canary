//! Keeps loaded SQLite pages separate from work that exists only in this session.

use std::collections::{BTreeMap, HashSet};

use crate::{History, HistoryItem, HistoryPage};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TimelineId {
    Live(u64),
    Session(u64),
    Persisted(i64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimelineStatus {
    Live,
    Session,
    Persisted,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TimelineEntry {
    pub id: TimelineId,
    pub status: TimelineStatus,
    pub item: HistoryItem,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PendingUndo {
    pub items: Vec<HistoryItem>,
}

#[derive(Default)]
pub struct UnifiedTimeline {
    ephemeral: BTreeMap<TimelineId, TimelineEntry>,
    persisted: Vec<TimelineEntry>,
    ids: HashSet<i64>,
    offset: usize,
    total: usize,
}

impl UnifiedTimeline {
    pub fn entries(&self) -> impl Iterator<Item = &TimelineEntry> {
        self.ephemeral.values().rev().chain(&self.persisted)
    }

    pub fn offset(&self) -> usize {
        self.offset
    }

    pub fn total(&self) -> usize {
        self.total
    }

    pub fn has_more(&self) -> bool {
        self.offset < self.total
    }

    pub fn replace_page(&mut self, page: HistoryPage) {
        self.persisted.clear();
        self.ids.clear();
        self.offset = 0;
        self.append_page(page);
    }

    pub fn append_page(&mut self, page: HistoryPage) {
        self.offset += page.items.len();
        self.total = page.total;
        for item in page.items {
            if self.ids.insert(item.id) {
                self.persisted.push(Self::persisted_entry(item));
            }
        }
    }

    pub fn insert_live(&mut self, id: u64, item: HistoryItem) {
        let id = TimelineId::Live(id);
        self.ephemeral.insert(
            id,
            TimelineEntry {
                id,
                status: TimelineStatus::Live,
                item,
            },
        );
    }

    pub fn insert_session(&mut self, id: u64, item: HistoryItem) {
        let id = TimelineId::Session(id);
        self.ephemeral.insert(
            id,
            TimelineEntry {
                id,
                status: TimelineStatus::Session,
                item,
            },
        );
    }

    pub fn promote_live_task(&mut self, id: u64, item: HistoryItem) {
        self.promote(TimelineId::Live(id), item);
    }

    pub fn promote_session_item(&mut self, id: u64, item: HistoryItem) {
        self.promote(TimelineId::Session(id), item);
    }

    fn promote(&mut self, ephemeral: TimelineId, item: HistoryItem) {
        self.ephemeral.remove(&ephemeral);
        if self.ids.insert(item.id) {
            self.persisted.insert(0, Self::persisted_entry(item));
        }
    }

    fn persisted_entry(item: HistoryItem) -> TimelineEntry {
        TimelineEntry {
            id: TimelineId::Persisted(item.id),
            status: TimelineStatus::Persisted,
            item,
        }
    }

    pub fn restore_deleted(
        &mut self,
        history: &mut History,
        undo: &PendingUndo,
    ) -> anyhow::Result<Vec<HistoryItem>> {
        let restored = history.restore_items(&undo.items)?;
        for item in restored.iter().rev() {
            if self.ids.insert(item.id) {
                self.persisted
                    .insert(0, Self::persisted_entry(item.clone()));
            }
        }
        Ok(restored)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn promotion_deduplicates_a_row_already_loaded_from_sqlite() {
        let item = HistoryItem {
            id: 17,
            ..Default::default()
        };
        let mut timeline = UnifiedTimeline::default();
        timeline.insert_live(1, HistoryItem::default());
        timeline.replace_page(HistoryPage {
            items: vec![item.clone()],
            total: 1,
        });
        assert_eq!(timeline.entries().count(), 2);
        timeline.promote_live_task(1, item);
        assert_eq!(
            timeline.entries().map(|e| e.id).collect::<Vec<_>>(),
            [TimelineId::Persisted(17)]
        );
        assert!(!timeline.has_more());
    }
}
