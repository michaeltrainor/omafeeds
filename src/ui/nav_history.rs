use crate::models::{BriefScope, BriefWindow, NavTarget};

pub const MAX_NAV_HISTORY: usize = 100;

/// Snapshot of the user's navigable location across views, articles, digests, and catalog filters.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NavEntry {
    pub nav: NavTarget,
    pub selected_article_id: Option<i64>,
    pub selected_digest_id: Option<i64>,
    pub brief_scope: BriefScope,
    pub brief_window: BriefWindow,
    pub selected_catalog_category: String,
    pub unread_only: bool,
}

impl NavEntry {
    pub fn new(nav: NavTarget) -> Self {
        Self {
            nav,
            selected_article_id: None,
            selected_digest_id: None,
            brief_scope: BriefScope::AllFeeds,
            brief_window: BriefWindow::Today,
            selected_catalog_category: "All".into(),
            unread_only: false,
        }
    }
}

/// Bounded browser-style Back / Forward navigation history stack.
#[derive(Debug, Clone)]
pub struct NavHistory {
    entries: Vec<NavEntry>,
    cursor: usize,
    max_entries: usize,
}

impl NavHistory {
    pub fn new(initial: NavEntry) -> Self {
        Self::with_capacity(initial, MAX_NAV_HISTORY)
    }

    pub fn with_capacity(initial: NavEntry, max_entries: usize) -> Self {
        Self {
            entries: vec![initial],
            cursor: 0,
            max_entries: max_entries.max(2),
        }
    }

    pub fn current(&self) -> &NavEntry {
        &self.entries[self.cursor]
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn cursor(&self) -> usize {
        self.cursor
    }

    pub fn can_go_back(&self) -> bool {
        self.cursor > 0
    }

    pub fn can_go_forward(&self) -> bool {
        self.cursor + 1 < self.entries.len()
    }

    /// Record a new navigation entry, deduplicating against the current entry and truncating
    /// any forward branch. Returns `true` if a new entry was pushed.
    pub fn push(&mut self, entry: NavEntry) -> bool {
        if self.entries.get(self.cursor) == Some(&entry) {
            return false;
        }
        self.entries.truncate(self.cursor + 1);
        self.entries.push(entry);
        self.cursor = self.entries.len() - 1;
        if self.entries.len() > self.max_entries {
            let overflow = self.entries.len() - self.max_entries;
            self.entries.drain(0..overflow);
            self.cursor = self.cursor.saturating_sub(overflow);
        }
        true
    }

    /// Replace the current history entry in-place (used when initial hydration populates
    /// default article/digest IDs without constituting a user navigation step).
    pub fn replace_current(&mut self, entry: NavEntry) {
        if let Some(slot) = self.entries.get_mut(self.cursor) {
            *slot = entry;
        }
    }

    pub fn go_back(&mut self) -> Option<NavEntry> {
        if self.cursor == 0 {
            return None;
        }
        self.cursor -= 1;
        self.entries.get(self.cursor).cloned()
    }

    pub fn go_forward(&mut self) -> Option<NavEntry> {
        if self.cursor + 1 >= self.entries.len() {
            return None;
        }
        self.cursor += 1;
        self.entries.get(self.cursor).cloned()
    }

    /// Remove stale entries referencing an unsubscribed feed and collapse consecutive duplicates.
    pub fn prune_feed(&mut self, feed_id: i64) {
        let mut new_entries: Vec<NavEntry> = Vec::with_capacity(self.entries.len());
        let mut new_cursor = 0usize;

        for (idx, entry) in self.entries.iter().enumerate() {
            let is_removed = entry.nav == NavTarget::Feed(feed_id);
            if !is_removed {
                let is_dup = new_entries.last() == Some(entry);
                if !is_dup {
                    new_entries.push(entry.clone());
                }
            }
            if idx == self.cursor {
                new_cursor = new_entries.len().saturating_sub(1);
            }
        }

        if new_entries.is_empty() {
            new_entries.push(NavEntry::new(NavTarget::AllArticles));
            new_cursor = 0;
        }

        self.entries = new_entries;
        self.cursor = new_cursor.min(self.entries.len() - 1);
    }
}
