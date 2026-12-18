use std::cell::RefCell;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use quick_xml::events::{BytesEnd, BytesStart, Event};
use quick_xml::{Reader, Writer};
use rusqlite::{Connection, OptionalExtension, params};

use crate::bridges::{
    BridgeArticleRef, BridgeRelationship, CrossFeedSense, StoryBridge, StoryTension,
};
use crate::catalog::curated_catalog;
use crate::feeds::{ParsedArticle, starter_subscriptions};
use crate::graph::RelatedArticle;
use crate::models::{
    Article, BriefScope, BriefWindow, CatalogEntry, CoverageComparison, DigestRecord, Feed,
    FeedHealthReport, NavTarget, SmartCounts, SortOrder, classify_feed_health,
};
use crate::signals::{is_article_muted, matches_keyword};

pub struct Storage {
    pub(crate) conn: Connection,
    /// Last `find_related_articles` result, so the reader can repaint without re-querying.
    related_cache: RefCell<Option<(i64, usize, Vec<RelatedArticle>)>>,
}

impl Storage {
    pub fn default_db_path() -> PathBuf {
        dirs::data_local_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("omafeeds")
            .join("omafeeds.db")
    }

    pub fn open_default() -> Result<Self> {
        Self::open_at(&Self::default_db_path())
    }

    pub fn open_at(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .with_context(|| format!("creating data directory {}", parent.display()))?;
        }
        let conn = Connection::open(path)
            .with_context(|| format!("opening SQLite DB at {}", path.display()))?;
        conn.busy_timeout(Duration::from_millis(5000))
            .context("configuring SQLite busy_timeout")?;
        let storage = Self {
            conn,
            related_cache: RefCell::new(None),
        };
        storage.init_schema()?;
        Ok(storage)
    }

    pub fn open_in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory().context("opening in-memory SQLite DB")?;
        let storage = Self {
            conn,
            related_cache: RefCell::new(None),
        };
        storage.init_schema()?;
        Ok(storage)
    }

    fn init_schema(&self) -> Result<()> {
        self.conn.execute_batch(
            "
            PRAGMA journal_mode = WAL;
            PRAGMA synchronous = NORMAL;
            PRAGMA busy_timeout = 5000;
            PRAGMA foreign_keys = ON;

            CREATE TABLE IF NOT EXISTS feeds (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                title TEXT NOT NULL,
                url TEXT NOT NULL UNIQUE,
                site_url TEXT NOT NULL DEFAULT '',
                category TEXT NOT NULL DEFAULT 'General',
                description TEXT NOT NULL DEFAULT '',
                icon_url TEXT,
                last_fetched_at TEXT,
                last_error TEXT
            );

            CREATE TABLE IF NOT EXISTS articles (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                feed_id INTEGER NOT NULL REFERENCES feeds(id) ON DELETE CASCADE,
                guid TEXT NOT NULL,
                title TEXT NOT NULL,
                url TEXT NOT NULL,
                author TEXT,
                summary TEXT NOT NULL DEFAULT '',
                content_html TEXT NOT NULL DEFAULT '',
                content_text TEXT NOT NULL DEFAULT '',
                image_url TEXT,
                published_at TEXT NOT NULL,
                is_read INTEGER NOT NULL DEFAULT 0,
                is_starred INTEGER NOT NULL DEFAULT 0,
                is_read_later INTEGER NOT NULL DEFAULT 0,
                ai_summary TEXT,
                ai_takeaways TEXT,
                full_content_html TEXT,
                full_content_text TEXT,
                full_image_url TEXT,
                full_fetched_at TEXT,
                fetched_at TEXT NOT NULL,
                UNIQUE(feed_id, guid)
            );

            CREATE INDEX IF NOT EXISTS idx_articles_feed_id ON articles(feed_id);
            CREATE INDEX IF NOT EXISTS idx_articles_published ON articles(published_at DESC);
            CREATE INDEX IF NOT EXISTS idx_articles_flags ON articles(is_read, is_starred, is_read_later);
            CREATE INDEX IF NOT EXISTS idx_articles_feed_read ON articles(feed_id, is_read);
            CREATE INDEX IF NOT EXISTS idx_articles_read_published ON articles(is_read, published_at DESC);
            CREATE INDEX IF NOT EXISTS idx_articles_read_fetched ON articles(is_read, fetched_at);
            CREATE INDEX IF NOT EXISTS idx_articles_starred_pub ON articles(is_starred, published_at DESC);
            CREATE INDEX IF NOT EXISTS idx_articles_later_pub ON articles(is_read_later, published_at DESC);
            CREATE INDEX IF NOT EXISTS idx_feeds_category ON feeds(category);

            CREATE TABLE IF NOT EXISTS catalog_feeds (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                title TEXT NOT NULL,
                url TEXT NOT NULL UNIQUE,
                site_url TEXT NOT NULL DEFAULT '',
                category TEXT NOT NULL,
                description TEXT NOT NULL DEFAULT '',
                tags TEXT NOT NULL DEFAULT '',
                source TEXT NOT NULL DEFAULT 'curated',
                verified INTEGER NOT NULL DEFAULT 1,
                source_kind TEXT NOT NULL DEFAULT 'publication',
                featured INTEGER NOT NULL DEFAULT 0,
                popularity INTEGER NOT NULL DEFAULT 50
            );

            CREATE INDEX IF NOT EXISTS idx_catalog_category ON catalog_feeds(category);

            CREATE TABLE IF NOT EXISTS digests (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                title TEXT NOT NULL,
                content TEXT NOT NULL,
                agent_name TEXT NOT NULL,
                created_at TEXT NOT NULL,
                scope TEXT NOT NULL DEFAULT 'all',
                time_window TEXT NOT NULL DEFAULT 'today'
            );

            CREATE TABLE IF NOT EXISTS app_meta (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS coverage_comparisons (
                cache_key TEXT PRIMARY KEY,
                primary_article_id INTEGER NOT NULL,
                comparison_json TEXT NOT NULL,
                agent_name TEXT NOT NULL,
                created_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS story_bridges (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                cache_key TEXT NOT NULL,
                position INTEGER NOT NULL,
                article_ids TEXT NOT NULL,
                categories TEXT NOT NULL,
                headlines TEXT NOT NULL,
                sources TEXT NOT NULL,
                urls TEXT NOT NULL,
                relationship TEXT NOT NULL,
                insight TEXT NOT NULL,
                agent_name TEXT NOT NULL,
                created_at TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_story_bridges_cache ON story_bridges(cache_key);

            CREATE TABLE IF NOT EXISTS story_tensions (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                cache_key TEXT NOT NULL,
                position INTEGER NOT NULL,
                topic TEXT NOT NULL,
                thesis_article_id INTEGER NOT NULL,
                thesis_headline TEXT NOT NULL,
                thesis_source TEXT NOT NULL,
                thesis TEXT NOT NULL,
                counter_article_id INTEGER NOT NULL,
                counter_headline TEXT NOT NULL,
                counter_source TEXT NOT NULL,
                counter_argument TEXT NOT NULL,
                agent_name TEXT NOT NULL,
                created_at TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_story_tensions_cache ON story_tensions(cache_key);
            ",
        )?;
        self.ensure_feed_health_columns()?;
        self.drop_retired_dossier_tables()?;
        self.migrate_articles_full_content_columns()?;
        self.migrate_digests_columns()?;
        self.migrate_catalog_columns()?;
        self.init_storylines_schema()?;
        crate::graph::ensure_schema(&self.conn)?;
        crate::research::ensure_schema(&self.conn)?;
        crate::investigation::ensure_schema(&self.conn)?;
        if let Err(err) = crate::graph::backfill_unindexed(&self.conn, 500) {
            log::warn!("concept backfill failed: {err:#}");
        }
        Ok(())
    }

    fn migrate_catalog_columns(&self) -> Result<()> {
        let mut stmt = self.conn.prepare("PRAGMA table_info(catalog_feeds)")?;
        let existing: Vec<String> = stmt
            .query_map([], |row| row.get::<_, String>(1))?
            .filter_map(|r| r.ok())
            .collect();
        let additions = [
            ("source_kind", "TEXT NOT NULL DEFAULT 'publication'"),
            ("featured", "INTEGER NOT NULL DEFAULT 0"),
            ("popularity", "INTEGER NOT NULL DEFAULT 50"),
        ];
        for (col, ddl) in additions {
            if !existing.iter().any(|c| c == col) {
                self.conn.execute(
                    &format!("ALTER TABLE catalog_feeds ADD COLUMN {col} {ddl}"),
                    [],
                )?;
            }
        }
        Ok(())
    }

    fn drop_retired_dossier_tables(&self) -> Result<()> {
        self.conn.execute_batch(
            "DROP TABLE IF EXISTS dossier_items;
             DROP TABLE IF EXISTS dossiers;",
        )?;
        Ok(())
    }

    pub fn table_names(&self) -> Result<Vec<String>> {
        let mut stmt = self
            .conn
            .prepare("SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name")?;
        let rows = stmt.query_map([], |row| row.get(0))?;
        let mut names = Vec::new();
        for row in rows {
            names.push(row?);
        }
        Ok(names)
    }

    fn ensure_feed_health_columns(&self) -> Result<()> {
        let mut stmt = self.conn.prepare("PRAGMA table_info(feeds)")?;
        let mut has_consecutive_failures = false;
        let mut has_logo_url = false;
        let rows = stmt.query_map([], |row| row.get::<_, String>(1))?;
        for col in rows {
            match col?.as_str() {
                "consecutive_failures" => has_consecutive_failures = true,
                "logo_url" => has_logo_url = true,
                _ => {}
            }
        }
        if !has_consecutive_failures {
            self.conn.execute(
                "ALTER TABLE feeds ADD COLUMN consecutive_failures INTEGER NOT NULL DEFAULT 0",
                [],
            )?;
        }
        if !has_logo_url {
            self.conn
                .execute("ALTER TABLE feeds ADD COLUMN logo_url TEXT", [])?;
        }
        Ok(())
    }

    fn migrate_articles_full_content_columns(&self) -> Result<()> {
        let mut stmt = self.conn.prepare("PRAGMA table_info(articles)")?;
        let existing: HashSet<String> = stmt
            .query_map([], |row| row.get::<_, String>(1))?
            .filter_map(Result::ok)
            .collect();

        for (col, ty) in [
            ("full_content_html", "TEXT"),
            ("full_content_text", "TEXT"),
            ("full_image_url", "TEXT"),
            ("full_fetched_at", "TEXT"),
        ] {
            if !existing.contains(col) {
                self.conn.execute(
                    &format!("ALTER TABLE articles ADD COLUMN {col} {ty}"),
                    [],
                )?;
            }
        }
        Ok(())
    }

    fn migrate_digests_columns(&self) -> Result<()> {
        let mut stmt = self.conn.prepare("PRAGMA table_info(digests)")?;
        let cols: HashSet<String> = stmt
            .query_map([], |row| row.get::<_, String>(1))?
            .filter_map(Result::ok)
            .collect();
        if !cols.contains("scope") {
            self.conn.execute(
                "ALTER TABLE digests ADD COLUMN scope TEXT NOT NULL DEFAULT 'all'",
                [],
            )?;
        }
        if !cols.contains("time_window") {
            self.conn.execute(
                "ALTER TABLE digests ADD COLUMN time_window TEXT NOT NULL DEFAULT 'today'",
                [],
            )?;
        }
        Ok(())
    }

    /// Seeds starter subscriptions on first launch and keeps the curated catalog
    /// updated whenever a richer catalog version ships, without touching user subscriptions
    /// or agent-curated entries.
    pub fn seed_defaults_if_first_run(&self) -> Result<bool> {
        let catalog_version: Option<String> = self
            .conn
            .query_row(
                "SELECT value FROM app_meta WHERE key = 'catalog_version'",
                [],
                |row| row.get(0),
            )
            .optional()?;

        if catalog_version.as_deref() != Some("v3") {
            let catalog = curated_catalog();
            self.upsert_catalog_entries(&catalog)?;
            let _ = self.sync_subscriptions_into_catalog();
            self.conn.execute(
                "INSERT OR REPLACE INTO app_meta (key, value) VALUES ('catalog_version', 'v3')",
                [],
            )?;
        }

        let already_seeded: Option<String> = self
            .conn
            .query_row(
                "SELECT value FROM app_meta WHERE key = 'seeded_v1'",
                [],
                |row| row.get(0),
            )
            .optional()?;

        if already_seeded.is_some() {
            return Ok(false);
        }

        let feed_count: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM feeds", [], |r| r.get(0))?;
        if feed_count == 0 {
            for spec in starter_subscriptions() {
                let _ = self.add_feed(
                    spec.title,
                    spec.url,
                    spec.site_url,
                    spec.category,
                    spec.description,
                    None,
                );
            }
        }

        self.conn.execute(
            "INSERT OR REPLACE INTO app_meta (key, value) VALUES ('seeded_v1', '1')",
            [],
        )?;
        Ok(true)
    }

    pub fn add_feed(
        &self,
        title: &str,
        url: &str,
        site_url: &str,
        category: &str,
        description: &str,
        icon_url: Option<&str>,
    ) -> Result<i64> {
        let cat = if category.trim().is_empty() {
            "General"
        } else {
            category.trim()
        };
        self.conn.execute(
            "INSERT INTO feeds (title, url, site_url, category, description, icon_url)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(url) DO UPDATE SET
               title = excluded.title,
               site_url = CASE WHEN excluded.site_url != '' THEN excluded.site_url ELSE feeds.site_url END,
               category = excluded.category,
               description = CASE WHEN excluded.description != '' THEN excluded.description ELSE feeds.description END,
               icon_url = COALESCE(excluded.icon_url, feeds.icon_url)",
            params![title, url, site_url, cat, description, icon_url],
        )?;
        let id: i64 = self
            .conn
            .query_row("SELECT id FROM feeds WHERE url = ?1", params![url], |r| {
                r.get(0)
            })?;
        Ok(id)
    }

    pub fn delete_feed(&self, feed_id: i64) -> Result<()> {
        self.conn
            .execute("DELETE FROM feeds WHERE id = ?1", params![feed_id])?;
        Ok(())
    }

    pub fn update_feed_category(&self, feed_id: i64, category: &str) -> Result<()> {
        let cat = if category.trim().is_empty() {
            "General"
        } else {
            category.trim()
        };
        self.conn.execute(
            "UPDATE feeds SET category = ?1 WHERE id = ?2",
            params![cat, feed_id],
        )?;
        Ok(())
    }

    pub fn record_feed_fetch_success(
        &self,
        feed_id: i64,
        title: Option<&str>,
        site_url: Option<&str>,
        description: Option<&str>,
        icon_url: Option<&str>,
    ) -> Result<()> {
        let now = Utc::now().to_rfc3339();
        self.conn.execute(
            "UPDATE feeds SET
               last_fetched_at = ?1,
               last_error = NULL,
               consecutive_failures = 0,
               title = COALESCE(NULLIF(?2, ''), title),
               site_url = COALESCE(NULLIF(?3, ''), site_url),
               description = COALESCE(NULLIF(?4, ''), description),
               icon_url = COALESCE(?5, icon_url)
             WHERE id = ?6",
            params![now, title, site_url, description, icon_url, feed_id],
        )?;
        Ok(())
    }

    /// Stores a discovered site icon without touching fetch time or an icon already saved.
    pub fn set_feed_icon_if_empty(&self, feed_id: i64, icon_url: &str) -> Result<bool> {
        let icon_url = icon_url.trim();
        if icon_url.is_empty() {
            return Ok(false);
        }
        let changed = self.conn.execute(
            "UPDATE feeds SET icon_url = ?1
             WHERE id = ?2 AND (icon_url IS NULL OR trim(icon_url) = '')",
            params![icon_url, feed_id],
        )?;
        Ok(changed > 0)
    }

    /// Stores a transparent header logo without replacing one already saved.
    pub fn set_feed_logo_if_empty(&self, feed_id: i64, logo_url: &str) -> Result<bool> {
        let logo_url = logo_url.trim();
        if logo_url.is_empty() {
            return Ok(false);
        }
        let changed = self.conn.execute(
            "UPDATE feeds SET logo_url = ?1
             WHERE id = ?2 AND (logo_url IS NULL OR trim(logo_url) = '')",
            params![logo_url, feed_id],
        )?;
        Ok(changed > 0)
    }

    pub fn record_feed_fetch_error(&self, feed_id: i64, error: &str) -> Result<()> {
        let now = Utc::now().to_rfc3339();
        self.conn.execute(
            "UPDATE feeds SET
               last_fetched_at = ?1,
               last_error = ?2,
               consecutive_failures = consecutive_failures + 1
             WHERE id = ?3",
            params![now, error, feed_id],
        )?;
        Ok(())
    }

    pub fn list_feeds(&self) -> Result<Vec<Feed>> {
        let mut stmt = self.conn.prepare(
            "SELECT
                f.id, f.title, f.url, f.site_url, f.category, f.description,
                f.icon_url, f.logo_url, f.last_fetched_at, f.last_error,
                COALESCE(SUM(CASE WHEN a.is_read = 0 THEN 1 ELSE 0 END), 0) AS unread_count,
                COUNT(a.id) AS total_count
             FROM feeds f
             LEFT JOIN articles a ON a.feed_id = f.id
             GROUP BY f.id
             ORDER BY f.category COLLATE NOCASE ASC, f.title COLLATE NOCASE ASC",
        )?;

        let rows = stmt.query_map([], |row| {
            let last_fetched_raw: Option<String> = row.get(8)?;
            let last_fetched_at = last_fetched_raw
                .and_then(|s| DateTime::parse_from_rfc3339(&s).ok())
                .map(|dt| dt.with_timezone(&Utc));
            Ok(Feed {
                id: row.get(0)?,
                title: row.get(1)?,
                url: row.get(2)?,
                site_url: row.get(3)?,
                category: row.get(4)?,
                description: row.get(5)?,
                icon_url: row.get(6)?,
                logo_url: row.get(7)?,
                last_fetched_at,
                last_error: row.get(9)?,
                unread_count: row.get::<_, i64>(10)? as usize,
                total_count: row.get::<_, i64>(11)? as usize,
            })
        })?;

        let mut feeds = Vec::new();
        for r in rows {
            feeds.push(r?);
        }
        Ok(feeds)
    }

    pub fn subscribed_urls(&self) -> Result<HashSet<String>> {
        let mut stmt = self.conn.prepare("SELECT url FROM feeds")?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
        let mut set = HashSet::new();
        for r in rows {
            set.insert(r?.trim_end_matches('/').to_lowercase());
        }
        Ok(set)
    }

    // --- Feed Health & Noise Doctor ---

    pub fn update_feed_url(
        &self,
        feed_id: i64,
        new_url: &str,
        title: Option<&str>,
        site_url: Option<&str>,
        description: Option<&str>,
        icon_url: Option<&str>,
    ) -> Result<()> {
        let trimmed = new_url.trim();
        if trimmed.is_empty() {
            return Err(anyhow::anyhow!("Feed URL cannot be empty"));
        }
        let conflict: Option<i64> = self
            .conn
            .query_row(
                "SELECT id FROM feeds WHERE url = ?1 AND id != ?2",
                params![trimmed, feed_id],
                |r| r.get(0),
            )
            .optional()?;
        if conflict.is_some() {
            return Err(anyhow::anyhow!(
                "Discovered feed URL ({trimmed}) is already subscribed by another feed"
            ));
        }

        let now = Utc::now().to_rfc3339();
        let updated = self.conn.execute(
            "UPDATE feeds SET
               url = ?1,
               last_fetched_at = ?2,
               last_error = NULL,
               consecutive_failures = 0,
               title = COALESCE(NULLIF(?3, ''), title),
               site_url = COALESCE(NULLIF(?4, ''), site_url),
               description = COALESCE(NULLIF(?5, ''), description),
               icon_url = COALESCE(?6, icon_url)
             WHERE id = ?7",
            params![trimmed, now, title, site_url, description, icon_url, feed_id],
        )?;
        if updated == 0 {
            return Err(anyhow::anyhow!("Feed {feed_id} not found"));
        }
        Ok(())
    }

    pub fn list_feed_health(&self) -> Result<Vec<FeedHealthReport>> {
        self.list_feed_health_at(Utc::now())
    }

    pub fn list_feed_health_at(&self, now: DateTime<Utc>) -> Result<Vec<FeedHealthReport>> {
        let cutoff_30d = (now - chrono::Duration::days(30)).to_rfc3339();
        let mut stmt = self.conn.prepare(
            "SELECT
                f.id,
                f.title,
                f.url,
                f.site_url,
                f.category,
                f.last_fetched_at,
                f.last_error,
                f.consecutive_failures,
                COUNT(a.id) AS total_articles,
                COALESCE(SUM(CASE WHEN a.is_read = 1 THEN 1 ELSE 0 END), 0) AS read_articles,
                COALESCE(SUM(CASE WHEN a.is_read = 0 THEN 1 ELSE 0 END), 0) AS unread_articles,
                COALESCE(SUM(CASE WHEN a.published_at >= ?1 THEN 1 ELSE 0 END), 0) AS recent_30d,
                MAX(a.published_at) AS last_published_at
             FROM feeds f
             LEFT JOIN articles a ON a.feed_id = f.id
             GROUP BY f.id",
        )?;

        let rows = stmt.query_map(params![cutoff_30d], |row| {
            let last_fetched_raw: Option<String> = row.get(5)?;
            let last_fetched_at = last_fetched_raw
                .and_then(|s| DateTime::parse_from_rfc3339(&s).ok())
                .map(|dt| dt.with_timezone(&Utc));
            let last_error: Option<String> = row.get(6)?;
            let consecutive_failures = row.get::<_, i64>(7)?.max(0) as u32;
            let total_articles = row.get::<_, i64>(8)?.max(0) as usize;
            let read_articles = row.get::<_, i64>(9)?.max(0) as usize;
            let unread_articles = row.get::<_, i64>(10)?.max(0) as usize;
            let recent_articles_30d = row.get::<_, i64>(11)?.max(0) as usize;
            let last_pub_raw: Option<String> = row.get(12)?;
            let last_published_at = last_pub_raw
                .and_then(|s| DateTime::parse_from_rfc3339(&s).ok())
                .map(|dt| dt.with_timezone(&Utc));

            let read_ratio = if total_articles > 0 {
                read_articles as f32 / total_articles as f32
            } else {
                0.0
            };
            let posts_per_week = (recent_articles_30d as f32) * 7.0 / 30.0;
            let status = classify_feed_health(
                last_fetched_at,
                last_error.as_deref(),
                consecutive_failures,
                total_articles,
                unread_articles,
                read_ratio,
                posts_per_week,
                last_published_at,
                now,
            );

            Ok(FeedHealthReport {
                feed_id: row.get(0)?,
                title: row.get(1)?,
                url: row.get(2)?,
                site_url: row.get(3)?,
                category: row.get(4)?,
                last_fetched_at,
                last_error,
                consecutive_failures,
                total_articles,
                read_articles,
                unread_articles,
                read_ratio,
                recent_articles_30d,
                posts_per_week,
                last_published_at,
                status,
            })
        })?;

        let mut reports = Vec::new();
        for r in rows {
            reports.push(r?);
        }
        reports.sort_by(|a, b| {
            a.status
                .sort_priority()
                .cmp(&b.status.sort_priority())
                .then_with(|| b.unread_articles.cmp(&a.unread_articles))
                .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
        });
        Ok(reports)
    }

    pub fn upsert_articles(&self, feed_id: i64, articles: &[ParsedArticle]) -> Result<usize> {
        Ok(self.upsert_articles_returning_new_ids(feed_id, articles)?.len())
    }

    pub fn upsert_articles_returning_new_ids(
        &self,
        feed_id: i64,
        articles: &[ParsedArticle],
    ) -> Result<Vec<i64>> {
        let now = Utc::now().to_rfc3339();
        let mut new_ids = Vec::new();
        let mut touched = Vec::new();
        let tx = rusqlite::Transaction::new_unchecked(
            &self.conn,
            rusqlite::TransactionBehavior::Immediate,
        )?;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO articles (
                    feed_id, guid, title, url, author, summary, content_html, content_text,
                    image_url, published_at, fetched_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
                 ON CONFLICT(feed_id, guid) DO UPDATE SET
                    title = excluded.title,
                    summary = CASE WHEN excluded.summary != '' THEN excluded.summary ELSE articles.summary END,
                    content_html = CASE WHEN length(excluded.content_html) > length(articles.content_html) THEN excluded.content_html ELSE articles.content_html END,
                    content_text = CASE WHEN length(excluded.content_text) > length(articles.content_text) THEN excluded.content_text ELSE articles.content_text END,
                    image_url = COALESCE(excluded.image_url, articles.image_url)",
            )?;

            for a in articles {
                let existed: i64 = tx.query_row(
                    "SELECT COUNT(*) FROM articles WHERE feed_id = ?1 AND guid = ?2",
                    params![feed_id, a.guid],
                    |r| r.get(0),
                )?;
                stmt.execute(params![
                    feed_id,
                    a.guid,
                    a.title,
                    a.url,
                    a.author,
                    a.summary,
                    a.content_html,
                    a.content_text,
                    a.image_url,
                    a.published_at.to_rfc3339(),
                    now,
                ])?;
                let id: i64 = tx.query_row(
                    "SELECT id FROM articles WHERE feed_id = ?1 AND guid = ?2",
                    params![feed_id, a.guid],
                    |r| r.get(0),
                )?;
                if existed == 0 {
                    new_ids.push(id);
                }
                touched.push(id);
            }
        }
        tx.commit()?;
        self.invalidate_related_cache();
        if let Err(err) = crate::graph::index_articles(&self.conn, &touched) {
            log::warn!("concept index update failed: {err:#}");
        }
        Ok(new_ids)
    }

    pub fn query_articles(
        &self,
        nav: &NavTarget,
        unread_only: bool,
        search_query: &str,
        sort: SortOrder,
        limit: usize,
    ) -> Result<Vec<Article>> {
        self.query_articles_filtered(nav, unread_only, search_query, &[], sort, limit)
    }

    pub fn query_articles_filtered(
        &self,
        nav: &NavTarget,
        unread_only: bool,
        search_query: &str,
        mute_keywords: &[String],
        sort: SortOrder,
        limit: usize,
    ) -> Result<Vec<Article>> {
        let mut sql = String::from(
            "SELECT
                a.id, a.feed_id, f.title, f.category, a.guid, a.title, a.url, a.author,
                a.summary, a.content_html, a.content_text, a.image_url, a.published_at,
                a.is_read, a.is_starred, a.is_read_later, a.ai_summary, a.ai_takeaways,
                a.full_content_html, a.full_content_text, a.full_image_url, a.full_fetched_at
             FROM articles a
             JOIN feeds f ON f.id = a.feed_id
             WHERE 1=1",
        );

        let mut dyn_params: Vec<rusqlite::types::Value> = Vec::new();

        match nav {
            NavTarget::AllArticles
            | NavTarget::AiBriefing
            | NavTarget::Storylines
            | NavTarget::Discover
            | NavTarget::Research => {}
            NavTarget::Unread => {
                sql.push_str(" AND a.is_read = 0");
            }
            NavTarget::Starred => {
                sql.push_str(" AND a.is_starred = 1");
            }
            NavTarget::ReadLater => {
                sql.push_str(" AND a.is_read_later = 1");
            }
            NavTarget::Category(cat) => {
                sql.push_str(" AND f.category = ?");
                dyn_params.push(rusqlite::types::Value::Text(cat.clone()));
            }
            NavTarget::Feed(id) => {
                sql.push_str(" AND a.feed_id = ?");
                dyn_params.push(rusqlite::types::Value::Integer(*id));
            }
        }

        if unread_only && !matches!(nav, NavTarget::Starred | NavTarget::ReadLater) {
            sql.push_str(" AND a.is_read = 0");
        }

        let trimmed_search = search_query.trim();
        let fts_expr = if trimmed_search.is_empty() {
            None
        } else {
            crate::graph::fts_match_expression(trimmed_search)
        };
        if let Some(expr) = &fts_expr {
            let pattern = format!("%{}%", trimmed_search.to_lowercase());
            sql.push_str(
                " AND (a.id IN (SELECT rowid FROM articles_fts WHERE articles_fts MATCH ?) OR lower(f.title) LIKE ? OR lower(COALESCE(a.author, '')) LIKE ?)",
            );
            dyn_params.push(rusqlite::types::Value::Text(expr.clone()));
            dyn_params.push(rusqlite::types::Value::Text(pattern.clone()));
            dyn_params.push(rusqlite::types::Value::Text(pattern));
        } else if !trimmed_search.is_empty() {
            let pattern = format!("%{}%", trimmed_search.to_lowercase());
            sql.push_str(
                " AND (lower(a.title) LIKE ? OR lower(a.summary) LIKE ? OR lower(a.content_text) LIKE ? OR lower(COALESCE(a.full_content_text, '')) LIKE ? OR lower(f.title) LIKE ? OR lower(COALESCE(a.author, '')) LIKE ?)",
            );
            for _ in 0..6 {
                dyn_params.push(rusqlite::types::Value::Text(pattern.clone()));
            }
        }

        let order = match sort {
            SortOrder::NewestFirst => "DESC",
            SortOrder::OldestFirst => "ASC",
        };
        sql.push_str(&format!(" ORDER BY a.published_at {order}"));

        if mute_keywords.is_empty() {
            sql.push_str(" LIMIT ?");
            dyn_params.push(rusqlite::types::Value::Integer(limit as i64));
            return self.collect_articles(&sql, &dyn_params);
        }

        // Mute rules need word boundaries for short tokens, so filter in pages
        // instead of loading every article body.
        sql.push_str(" LIMIT ? OFFSET ?");
        let mut out = Vec::new();
        let mut offset = 0i64;
        let batch = 400i64;
        for _ in 0..50 {
            let mut page_params = dyn_params.clone();
            page_params.push(rusqlite::types::Value::Integer(batch));
            page_params.push(rusqlite::types::Value::Integer(offset));
            let page = self.collect_articles(&sql, &page_params)?;
            let page_len = page.len();
            for article in page {
                if is_article_muted(&article, mute_keywords) {
                    continue;
                }
                out.push(article);
                if out.len() >= limit {
                    return Ok(out);
                }
            }
            if page_len < batch as usize {
                break;
            }
            offset += batch;
        }
        Ok(out)
    }

    fn collect_articles(
        &self,
        sql: &str,
        params: &[rusqlite::types::Value],
    ) -> Result<Vec<Article>> {
        let mut stmt = self.conn.prepare(sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(params.iter()), |row| {
            let pub_raw: String = row.get(12)?;
            let published_at = DateTime::parse_from_rfc3339(&pub_raw)
                .map(|dt| dt.with_timezone(&Utc))
                .unwrap_or_else(|_| Utc::now());
            Ok(Article {
                id: row.get(0)?,
                feed_id: row.get(1)?,
                feed_title: row.get(2)?,
                feed_category: row.get(3)?,
                guid: row.get(4)?,
                title: row.get(5)?,
                url: row.get(6)?,
                author: row.get(7)?,
                summary: row.get(8)?,
                content_html: row.get(9)?,
                content_text: row.get(10)?,
                image_url: row.get(11)?,
                published_at,
                is_read: row.get::<_, i64>(13)? != 0,
                is_starred: row.get::<_, i64>(14)? != 0,
                is_read_later: row.get::<_, i64>(15)? != 0,
                ai_summary: row.get(16)?,
                ai_takeaways: row.get(17)?,
                full_content_html: row.get(18)?,
                full_content_text: row.get(19)?,
                full_image_url: row.get(20)?,
                full_fetched_at: row
                    .get::<_, Option<String>>(21)?
                    .and_then(|s| DateTime::parse_from_rfc3339(&s).ok())
                    .map(|dt| dt.with_timezone(&Utc)),
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// Sidebar counts and feed badges. Mute rules are applied in one pass.
    pub fn filtered_library(
        &self,
        mute_keywords: &[String],
    ) -> Result<(crate::models::SmartCounts, Vec<Feed>)> {
        let mut feeds = self.list_feeds()?;
        if mute_keywords.is_empty() {
            return Ok((self.smart_counts()?, feeds));
        }
        let mut counts = crate::models::SmartCounts::default();
        let mut per_feed: std::collections::HashMap<i64, (usize, usize)> =
            std::collections::HashMap::new();
        let mut stmt = self.conn.prepare(
            "SELECT a.feed_id, a.title, a.summary, f.title, COALESCE(a.author, ''), a.is_read, a.is_starred, a.is_read_later
             FROM articles a
             JOIN feeds f ON f.id = a.feed_id",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, i64>(5)? != 0,
                row.get::<_, i64>(6)? != 0,
                row.get::<_, i64>(7)? != 0,
            ))
        })?;
        for row in rows {
            let (feed_id, title, summary, feed_title, author, is_read, is_starred, is_read_later) =
                row?;
            let muted = mute_keywords.iter().any(|kw| {
                matches_keyword(&title, kw)
                    || matches_keyword(&summary, kw)
                    || matches_keyword(&feed_title, kw)
                    || matches_keyword(&author, kw)
            });
            if muted {
                continue;
            }
            counts.all += 1;
            if !is_read {
                counts.unread += 1;
            }
            if is_starred {
                counts.starred += 1;
            }
            if is_read_later {
                counts.read_later += 1;
            }
            let entry = per_feed.entry(feed_id).or_insert((0, 0));
            entry.1 += 1;
            if !is_read {
                entry.0 += 1;
            }
        }
        for feed in &mut feeds {
            let (unread, total) = per_feed.get(&feed.id).copied().unwrap_or((0, 0));
            feed.unread_count = unread;
            feed.total_count = total;
        }
        Ok((counts, feeds))
    }

    pub fn list_feeds_filtered(&self, mute_keywords: &[String]) -> Result<Vec<Feed>> {
        let mut feeds = self.list_feeds()?;
        if mute_keywords.is_empty() {
            return Ok(feeds);
        }
        let mut counts: std::collections::HashMap<i64, (usize, usize)> =
            std::collections::HashMap::new();
        let mut stmt = self.conn.prepare(
            "SELECT a.feed_id, a.title, a.summary, f.title, COALESCE(a.author, ''), a.is_read
             FROM articles a
             JOIN feeds f ON f.id = a.feed_id",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, i64>(5)? != 0,
            ))
        })?;
        for r in rows {
            let (feed_id, title, summary, feed_title, author, is_read) = r?;
            let muted = mute_keywords.iter().any(|kw| {
                matches_keyword(&title, kw)
                    || matches_keyword(&summary, kw)
                    || matches_keyword(&feed_title, kw)
                    || matches_keyword(&author, kw)
            });
            if muted {
                continue;
            }
            let entry = counts.entry(feed_id).or_insert((0, 0));
            entry.1 += 1;
            if !is_read {
                entry.0 += 1;
            }
        }
        for feed in &mut feeds {
            let (unread, total) = counts.get(&feed.id).copied().unwrap_or((0, 0));
            feed.unread_count = unread;
            feed.total_count = total;
        }
        Ok(feeds)
    }

    pub fn smart_counts_filtered(&self, mute_keywords: &[String]) -> Result<SmartCounts> {
        if mute_keywords.is_empty() {
            return self.smart_counts();
        }
        let mut counts = SmartCounts::default();
        let mut stmt = self.conn.prepare(
            "SELECT a.title, a.summary, f.title, COALESCE(a.author, ''), a.is_read, a.is_starred, a.is_read_later
             FROM articles a
             JOIN feeds f ON f.id = a.feed_id",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, i64>(4)? != 0,
                row.get::<_, i64>(5)? != 0,
                row.get::<_, i64>(6)? != 0,
            ))
        })?;
        for r in rows {
            let (title, summary, feed_title, author, is_read, is_starred, is_read_later) = r?;
            let muted = mute_keywords.iter().any(|kw| {
                matches_keyword(&title, kw)
                    || matches_keyword(&summary, kw)
                    || matches_keyword(&feed_title, kw)
                    || matches_keyword(&author, kw)
            });
            if muted {
                continue;
            }
            counts.all += 1;
            if !is_read {
                counts.unread += 1;
            }
            if is_starred {
                counts.starred += 1;
            }
            if is_read_later {
                counts.read_later += 1;
            }
        }
        Ok(counts)
    }

    pub fn get_articles_by_ids(&self, ids: &[i64]) -> Result<Vec<Article>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let placeholders = vec!["?"; ids.len()].join(", ");
        let sql = format!(
            "SELECT
                a.id, a.feed_id, f.title, f.category, a.guid, a.title, a.url, a.author,
                a.summary, a.content_html, a.content_text, a.image_url, a.published_at,
                a.is_read, a.is_starred, a.is_read_later, a.ai_summary, a.ai_takeaways,
                a.full_content_html, a.full_content_text, a.full_image_url, a.full_fetched_at
             FROM articles a
             JOIN feeds f ON f.id = a.feed_id
             WHERE a.id IN ({placeholders})"
        );
        let dyn_params: Vec<rusqlite::types::Value> = ids
            .iter()
            .map(|id| rusqlite::types::Value::Integer(*id))
            .collect();
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(dyn_params.iter()), |row| {
            let pub_raw: String = row.get(12)?;
            let published_at = DateTime::parse_from_rfc3339(&pub_raw)
                .map(|dt| dt.with_timezone(&Utc))
                .unwrap_or_else(|_| Utc::now());
            let full_fetched_raw: Option<String> = row.get(21)?;
            let full_fetched_at = full_fetched_raw
                .and_then(|s| DateTime::parse_from_rfc3339(&s).ok())
                .map(|dt| dt.with_timezone(&Utc));
            Ok(Article {
                id: row.get(0)?,
                feed_id: row.get(1)?,
                feed_title: row.get(2)?,
                feed_category: row.get(3)?,
                guid: row.get(4)?,
                title: row.get(5)?,
                url: row.get(6)?,
                author: row.get(7)?,
                summary: row.get(8)?,
                content_html: row.get(9)?,
                content_text: row.get(10)?,
                image_url: row.get(11)?,
                published_at,
                is_read: row.get::<_, i64>(13)? != 0,
                is_starred: row.get::<_, i64>(14)? != 0,
                is_read_later: row.get::<_, i64>(15)? != 0,
                ai_summary: row.get(16)?,
                ai_takeaways: row.get(17)?,
                full_content_html: row.get(18)?,
                full_content_text: row.get(19)?,
                full_image_url: row.get(20)?,
                full_fetched_at,
            })
        })?;

        let mut by_id = std::collections::HashMap::new();
        for r in rows {
            let art = r?;
            by_id.insert(art.id, art);
        }

        let mut ordered = Vec::with_capacity(ids.len());
        let mut seen = HashSet::new();
        for id in ids {
            if seen.insert(*id)
                && let Some(art) = by_id.remove(id)
            {
                ordered.push(art);
            }
        }
        Ok(ordered)
    }

    /// Queries articles filtered by a `BriefScope` (all feeds or a specific category) and a
    /// `BriefWindow` (Today / 48h / 7d), ordered newest-first.
    pub fn query_articles_for_brief(
        &self,
        scope: &BriefScope,
        window: BriefWindow,
        unread_only: bool,
        limit: usize,
    ) -> Result<Vec<Article>> {
        let cutoff = window.cutoff(Utc::now()).to_rfc3339();
        let mut sql = String::from(
            "SELECT
                a.id, a.feed_id, f.title, f.category, a.guid, a.title, a.url, a.author,
                a.summary, a.content_html, a.content_text, a.image_url, a.published_at,
                a.is_read, a.is_starred, a.is_read_later, a.ai_summary, a.ai_takeaways,
                a.full_content_html, a.full_content_text, a.full_image_url, a.full_fetched_at
             FROM articles a
             JOIN feeds f ON f.id = a.feed_id
             WHERE a.published_at >= ?",
        );

        let mut dyn_params: Vec<rusqlite::types::Value> =
            vec![rusqlite::types::Value::Text(cutoff)];

        if let BriefScope::Category(cat) = scope {
            sql.push_str(" AND f.category = ?");
            dyn_params.push(rusqlite::types::Value::Text(cat.clone()));
        }

        if unread_only {
            sql.push_str(" AND a.is_read = 0");
        }

        sql.push_str(" ORDER BY a.published_at DESC LIMIT ?");
        dyn_params.push(rusqlite::types::Value::Integer(limit as i64));

        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(dyn_params.iter()), |row| {
            let pub_raw: String = row.get(12)?;
            let published_at = DateTime::parse_from_rfc3339(&pub_raw)
                .map(|dt| dt.with_timezone(&Utc))
                .unwrap_or_else(|_| Utc::now());
            let full_fetched_raw: Option<String> = row.get(21)?;
            let full_fetched_at = full_fetched_raw
                .and_then(|s| DateTime::parse_from_rfc3339(&s).ok())
                .map(|dt| dt.with_timezone(&Utc));
            Ok(Article {
                id: row.get(0)?,
                feed_id: row.get(1)?,
                feed_title: row.get(2)?,
                feed_category: row.get(3)?,
                guid: row.get(4)?,
                title: row.get(5)?,
                url: row.get(6)?,
                author: row.get(7)?,
                summary: row.get(8)?,
                content_html: row.get(9)?,
                content_text: row.get(10)?,
                image_url: row.get(11)?,
                published_at,
                is_read: row.get::<_, i64>(13)? != 0,
                is_starred: row.get::<_, i64>(14)? != 0,
                is_read_later: row.get::<_, i64>(15)? != 0,
                ai_summary: row.get(16)?,
                ai_takeaways: row.get(17)?,
                full_content_html: row.get(18)?,
                full_content_text: row.get(19)?,
                full_image_url: row.get(20)?,
                full_fetched_at,
            })
        })?;

        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn smart_counts(&self) -> Result<SmartCounts> {
        let (all, unread, starred, read_later): (i64, i64, i64, i64) = self.conn.query_row(
            "SELECT
                COUNT(*),
                COALESCE(SUM(CASE WHEN is_read = 0 THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN is_starred = 1 THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN is_read_later = 1 THEN 1 ELSE 0 END), 0)
             FROM articles",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )?;
        Ok(SmartCounts {
            all: all as usize,
            unread: unread as usize,
            starred: starred as usize,
            read_later: read_later as usize,
        })
    }

    pub fn get_article_by_id(&self, article_id: i64) -> Result<Option<Article>> {
        let mut stmt = self.conn.prepare(
            "SELECT
                a.id, a.feed_id, f.title, f.category, a.guid, a.title, a.url, a.author,
                a.summary, a.content_html, a.content_text, a.image_url, a.published_at,
                a.is_read, a.is_starred, a.is_read_later, a.ai_summary, a.ai_takeaways,
                a.full_content_html, a.full_content_text, a.full_image_url, a.full_fetched_at
             FROM articles a
             JOIN feeds f ON f.id = a.feed_id
             WHERE a.id = ?1",
        )?;
        let row = stmt
            .query_row(params![article_id], |row| {
                let pub_raw: String = row.get(12)?;
                let published_at = DateTime::parse_from_rfc3339(&pub_raw)
                    .map(|dt| dt.with_timezone(&Utc))
                    .unwrap_or_else(|_| Utc::now());
                let full_fetched_raw: Option<String> = row.get(21)?;
                let full_fetched_at = full_fetched_raw
                    .and_then(|s| DateTime::parse_from_rfc3339(&s).ok())
                    .map(|dt| dt.with_timezone(&Utc));
                Ok(Article {
                    id: row.get(0)?,
                    feed_id: row.get(1)?,
                    feed_title: row.get(2)?,
                    feed_category: row.get(3)?,
                    guid: row.get(4)?,
                    title: row.get(5)?,
                    url: row.get(6)?,
                    author: row.get(7)?,
                    summary: row.get(8)?,
                    content_html: row.get(9)?,
                    content_text: row.get(10)?,
                    image_url: row.get(11)?,
                    published_at,
                    is_read: row.get::<_, i64>(13)? != 0,
                    is_starred: row.get::<_, i64>(14)? != 0,
                    is_read_later: row.get::<_, i64>(15)? != 0,
                    ai_summary: row.get(16)?,
                    ai_takeaways: row.get(17)?,
                    full_content_html: row.get(18)?,
                    full_content_text: row.get(19)?,
                    full_image_url: row.get(20)?,
                    full_fetched_at,
                })
            })
            .optional()?;
        Ok(row)
    }

    pub fn count_recent_unread(&self, since: DateTime<Utc>) -> Result<usize> {
        let count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM articles WHERE is_read = 0 AND published_at >= ?1",
            params![since.to_rfc3339()],
            |r| r.get(0),
        )?;
        Ok(count as usize)
    }

    /// Returns per-feed daily article counts for the last `days` calendar days (oldest -> newest).
    pub fn feed_activity_sparklines(&self, days: usize) -> Result<std::collections::HashMap<i64, Vec<usize>>> {
        self.feed_activity_sparklines_at(days, Utc::now())
    }

    pub fn feed_activity_sparklines_at(
        &self,
        days: usize,
        now: DateTime<Utc>,
    ) -> Result<std::collections::HashMap<i64, Vec<usize>>> {
        let days = days.clamp(1, 30);
        let today = now.date_naive();
        let start_date = today - chrono::Duration::days((days - 1) as i64);
        let since_iso = format!("{}T00:00:00", start_date.format("%Y-%m-%d"));

        let mut stmt = self.conn.prepare(
            "SELECT feed_id, substr(published_at, 1, 10) AS day_str, COUNT(*)
             FROM articles
             WHERE published_at >= ?1
             GROUP BY feed_id, day_str",
        )?;
        let rows = stmt.query_map(params![since_iso], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?))
        })?;

        let mut out: std::collections::HashMap<i64, Vec<usize>> = std::collections::HashMap::new();
        for row in rows {
            let (feed_id, day_str, count) = row?;
            let Ok(date) = chrono::NaiveDate::parse_from_str(&day_str, "%Y-%m-%d") else {
                continue;
            };
            let delta = date.signed_duration_since(start_date).num_days();
            if delta >= 0 && (delta as usize) < days {
                let entry = out.entry(feed_id).or_insert_with(|| vec![0; days]);
                entry[delta as usize] += count.max(0) as usize;
            }
        }
        Ok(out)
    }

    pub fn get_meta(&self, key: &str) -> Result<Option<String>> {
        let value = self
            .conn
            .query_row(
                "SELECT value FROM app_meta WHERE key = ?1",
                params![key],
                |row| row.get(0),
            )
            .optional()?;
        Ok(value)
    }

    pub fn set_meta(&self, key: &str, value: &str) -> Result<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO app_meta (key, value) VALUES (?1, ?2)",
            params![key, value],
        )?;
        Ok(())
    }

    /// When the user last pressed Catch up. Absent means the bar looks at the last day.
    pub fn attention_since(&self) -> Result<DateTime<Utc>> {
        if let Some(raw) = self.get_meta("attention_since")?
            && let Ok(parsed) = DateTime::parse_from_rfc3339(&raw)
        {
            return Ok(parsed.with_timezone(&Utc));
        }
        Ok(Utc::now() - chrono::Duration::hours(24))
    }

    /// Unread articles first stored after `since`. This is the bar badge, not the lifetime unread count.
    pub fn count_arrived_unread_since(&self, since: DateTime<Utc>) -> Result<usize> {
        let count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM articles WHERE is_read = 0 AND fetched_at >= ?1",
            params![since.to_rfc3339()],
            |r| r.get(0),
        )?;
        Ok(count as usize)
    }

    pub fn attention_unread_count(&self) -> Result<usize> {
        self.count_arrived_unread_since(self.attention_since()?)
    }

    /// Unread articles arrived since `attention_since`, excluding articles matching `mute_keywords`.
    pub fn attention_unread_count_filtered(&self, mute_keywords: &[String]) -> Result<usize> {
        if mute_keywords.is_empty() {
            return self.attention_unread_count();
        }
        let since = self.attention_since()?.to_rfc3339();
        let mut stmt = self.conn.prepare(
            "SELECT a.title, a.summary, a.author, f.title, f.category
             FROM articles a
             JOIN feeds f ON f.id = a.feed_id
             WHERE a.is_read = 0 AND a.fetched_at >= ?1",
        )?;
        let rows = stmt.query_map(params![since], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Option<String>>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
            ))
        })?;
        let mut count = 0usize;
        for row in rows {
            let (title, summary, author, feed_title, feed_category) = row?;
            let author_s = author.as_deref().unwrap_or("");
            let muted = mute_keywords.iter().any(|kw| {
                crate::signals::matches_keyword(&title, kw)
                    || crate::signals::matches_keyword(&summary, kw)
                    || crate::signals::matches_keyword(&feed_title, kw)
                    || crate::signals::matches_keyword(&feed_category, kw)
                    || crate::signals::matches_keyword(author_s, kw)
            });
            if !muted {
                count += 1;
            }
        }
        Ok(count)
    }

    /// Marks unread articles published before `cutoff` as read, leaving `keep_ids` unread.
    pub fn mark_read_before(&self, cutoff: DateTime<Utc>, keep_ids: &[i64]) -> Result<usize> {
        let changed = if keep_ids.is_empty() {
            self.conn.execute(
                "UPDATE articles SET is_read = 1 WHERE is_read = 0 AND published_at < ?1",
                params![cutoff.to_rfc3339()],
            )?
        } else {
            let placeholders = vec!["?"; keep_ids.len()].join(", ");
            let sql = format!(
                "UPDATE articles SET is_read = 1 WHERE is_read = 0 AND published_at < ?1 AND id NOT IN ({placeholders})"
            );
            let mut values = Vec::with_capacity(1 + keep_ids.len());
            values.push(rusqlite::types::Value::Text(cutoff.to_rfc3339()));
            for id in keep_ids {
                values.push(rusqlite::types::Value::Integer(*id));
            }
            self.conn
                .execute(&sql, rusqlite::params_from_iter(values.iter()))?
        };
        self.set_meta("attention_since", &Utc::now().to_rfc3339())?;
        Ok(changed)
    }

    /// Newest articles with at most one row per feed, so the wire does not repeat a source.
    pub fn latest_distinct_sources(&self, limit: usize) -> Result<Vec<Article>> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let scan = limit.saturating_mul(8).max(limit);
        let recent = self.query_articles(
            &crate::models::NavTarget::AllArticles,
            false,
            "",
            crate::models::SortOrder::NewestFirst,
            scan,
        )?;
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for article in recent {
            if seen.insert(article.feed_id) {
                out.push(article);
                if out.len() >= limit {
                    break;
                }
            }
        }
        Ok(out)
    }

    pub fn set_article_read(&self, article_id: i64, is_read: bool) -> Result<()> {
        self.conn.execute(
            "UPDATE articles SET is_read = ?1 WHERE id = ?2",
            params![i64::from(is_read), article_id],
        )?;
        Ok(())
    }

    pub fn set_article_starred(&self, article_id: i64, is_starred: bool) -> Result<()> {
        self.conn.execute(
            "UPDATE articles SET is_starred = ?1 WHERE id = ?2",
            params![i64::from(is_starred), article_id],
        )?;
        Ok(())
    }

    pub fn set_article_read_later(&self, article_id: i64, is_read_later: bool) -> Result<()> {
        self.conn.execute(
            "UPDATE articles SET is_read_later = ?1 WHERE id = ?2",
            params![i64::from(is_read_later), article_id],
        )?;
        Ok(())
    }

    pub fn toggle_article_starred(&self, article_id: i64) -> Result<bool> {
        self.conn.execute(
            "UPDATE articles SET is_starred = CASE WHEN is_starred = 0 THEN 1 ELSE 0 END WHERE id = ?1",
            params![article_id],
        )?;
        let val: i64 = self.conn.query_row(
            "SELECT is_starred FROM articles WHERE id = ?1",
            params![article_id],
            |r| r.get(0),
        )?;
        Ok(val != 0)
    }

    pub fn toggle_article_read_later(&self, article_id: i64) -> Result<bool> {
        self.conn.execute(
            "UPDATE articles SET is_read_later = CASE WHEN is_read_later = 0 THEN 1 ELSE 0 END WHERE id = ?1",
            params![article_id],
        )?;
        let val: i64 = self.conn.query_row(
            "SELECT is_read_later FROM articles WHERE id = ?1",
            params![article_id],
            |r| r.get(0),
        )?;
        Ok(val != 0)
    }

    pub fn mark_all_read(&self, nav: &NavTarget) -> Result<usize> {
        let changed = match nav {
            NavTarget::Category(cat) => self.conn.execute(
                "UPDATE articles SET is_read = 1 WHERE is_read = 0 AND feed_id IN (SELECT id FROM feeds WHERE category = ?1)",
                params![cat],
            )?,
            NavTarget::Feed(id) => self.conn.execute(
                "UPDATE articles SET is_read = 1 WHERE is_read = 0 AND feed_id = ?1",
                params![id],
            )?,
            NavTarget::Starred => self.conn.execute(
                "UPDATE articles SET is_read = 1 WHERE is_read = 0 AND is_starred = 1",
                [],
            )?,
            NavTarget::ReadLater => self.conn.execute(
                "UPDATE articles SET is_read = 1 WHERE is_read = 0 AND is_read_later = 1",
                [],
            )?,
            NavTarget::AiBriefing
            | NavTarget::Storylines
            | NavTarget::Discover
            | NavTarget::Research => 0,
            _ => self
                .conn
                .execute("UPDATE articles SET is_read = 1 WHERE is_read = 0", [])?,
        };
        Ok(changed)
    }

    pub fn save_article_ai_summary(&self, article_id: i64, summary: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE articles SET ai_summary = ?1 WHERE id = ?2",
            params![summary, article_id],
        )?;
        Ok(())
    }

    pub fn save_article_ai_takeaways(&self, article_id: i64, takeaways: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE articles SET ai_takeaways = ?1 WHERE id = ?2",
            params![takeaways, article_id],
        )?;
        Ok(())
    }

    pub fn save_article_full_content(
        &self,
        article_id: i64,
        full_html: &str,
        full_text: &str,
        hero_image_url: Option<&str>,
    ) -> Result<DateTime<Utc>> {
        let now = Utc::now();
        self.conn.execute(
            "UPDATE articles SET
                full_content_html = ?1,
                full_content_text = ?2,
                full_image_url = COALESCE(?3, full_image_url),
                image_url = COALESCE(image_url, ?3),
                full_fetched_at = ?4
             WHERE id = ?5",
            params![full_html, full_text, hero_image_url, now.to_rfc3339(), article_id],
        )?;
        self.invalidate_related_cache();
        if let Err(err) = crate::graph::index_article(&self.conn, article_id) {
            log::warn!("concept index update failed: {err:#}");
        }
        Ok(now)
    }

    fn invalidate_related_cache(&self) {
        *self.related_cache.borrow_mut() = None;
    }

    /// Cross-feed articles that share local concepts with `article_id`.
    /// The last result is cached so reader repaints stay off the query path.
    pub fn find_related_articles(
        &self,
        article_id: i64,
        limit: usize,
    ) -> Result<Vec<RelatedArticle>> {
        {
            let cache = self.related_cache.borrow();
            if let Some((cached_id, cached_limit, hits)) = cache.as_ref()
                && *cached_id == article_id
                && *cached_limit == limit
            {
                return Ok(hits.clone());
            }
        }
        let hits = crate::graph::find_related(&self.conn, article_id, limit)?;
        *self.related_cache.borrow_mut() = Some((article_id, limit, hits.clone()));
        Ok(hits)
    }

    /// Same lookup as `find_related_articles`, always reading SQLite.
    pub fn uncached_find_related_articles(
        &self,
        article_id: i64,
        limit: usize,
    ) -> Result<Vec<RelatedArticle>> {
        crate::graph::find_related(&self.conn, article_id, limit)
    }

    /// Concepts stored for an article, highest weight first. Omits index bookkeeping rows.
    pub fn list_article_concepts(&self, article_id: i64) -> Result<Vec<(String, String, f64)>> {
        crate::graph::list_article_concepts(&self.conn, article_id)
    }

    /// Article ids whose indexed text matches an FTS5 query.
    pub fn search_fts(&self, query: &str) -> Result<Vec<i64>> {
        crate::graph::search_fts(&self.conn, query)
    }

    // --- Catalog ---

    pub fn upsert_catalog_entries(&self, entries: &[CatalogEntry]) -> Result<usize> {
        let mut inserted = 0usize;
        let tx = rusqlite::Transaction::new_unchecked(
            &self.conn,
            rusqlite::TransactionBehavior::Immediate,
        )?;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO catalog_feeds (title, url, site_url, category, description, tags, source, verified, source_kind, featured, popularity)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
                 ON CONFLICT(url) DO UPDATE SET
                    title = CASE WHEN excluded.source = 'curated' OR catalog_feeds.source != 'curated' THEN excluded.title ELSE catalog_feeds.title END,
                    site_url = CASE WHEN excluded.site_url != '' THEN excluded.site_url ELSE catalog_feeds.site_url END,
                    category = CASE WHEN excluded.source = 'curated' OR catalog_feeds.source != 'curated' THEN excluded.category ELSE catalog_feeds.category END,
                    description = CASE WHEN excluded.source = 'curated' AND excluded.description != '' THEN excluded.description WHEN excluded.description != '' AND catalog_feeds.description = '' THEN excluded.description ELSE catalog_feeds.description END,
                    tags = CASE WHEN excluded.source = 'curated' AND excluded.tags != '' THEN excluded.tags WHEN excluded.tags != '' AND catalog_feeds.tags = '' THEN excluded.tags ELSE catalog_feeds.tags END,
                    source = CASE WHEN excluded.source = 'curated' THEN 'curated' ELSE catalog_feeds.source END,
                    verified = MAX(catalog_feeds.verified, excluded.verified),
                    source_kind = CASE WHEN excluded.source = 'curated' OR catalog_feeds.source != 'curated' THEN excluded.source_kind ELSE catalog_feeds.source_kind END,
                    featured = MAX(catalog_feeds.featured, excluded.featured),
                    popularity = MAX(catalog_feeds.popularity, excluded.popularity)",
            )?;

            for e in entries {
                let existed: i64 = tx.query_row(
                    "SELECT COUNT(*) FROM catalog_feeds WHERE url = ?1",
                    params![e.url],
                    |r| r.get(0),
                )?;
                let tags_str = e.tags.join(",");
                let pop = if e.popularity == 0 { 50 } else { e.popularity };
                stmt.execute(params![
                    e.title,
                    e.url,
                    e.site_url,
                    e.category,
                    e.description,
                    tags_str,
                    e.source,
                    i64::from(e.verified),
                    e.source_kind.as_str(),
                    i64::from(e.featured),
                    i64::from(pop),
                ])?;
                if existed == 0 {
                    inserted += 1;
                }
            }
        }
        tx.commit()?;
        Ok(inserted)
    }

    /// Promote the user's current subscribed feeds into the local catalog so
    /// their personal library enriches Discover & Search without overwriting curated metadata.
    pub fn sync_subscriptions_into_catalog(&self) -> Result<usize> {
        let feeds = self.list_feeds()?;
        let mut entries = Vec::with_capacity(feeds.len());
        for f in feeds {
            if f.url.trim().is_empty() || crate::catalog::is_junk_feed_url(&f.url, &f.title) {
                continue;
            }
            let cat = crate::catalog::normalize_subscription_category(&f.category);
            let tags = vec![cat.to_lowercase()];
            let source_kind = crate::models::CatalogSourceKind::infer_from_url(&f.url, &tags);
            let desc = if f.description.trim().is_empty() {
                format!("Subscribed source in {cat}.")
            } else {
                f.description.clone()
            };
            entries.push(CatalogEntry {
                id: 0,
                title: f.title,
                url: f.url,
                site_url: f.site_url,
                category: cat,
                description: desc,
                tags,
                source: "subscribed".into(),
                verified: true,
                source_kind,
                featured: false,
                popularity: 78,
            });
        }
        self.upsert_catalog_entries(&entries)
    }

    pub fn delete_catalog_urls(&self, urls: &[String]) -> Result<usize> {
        let mut deleted = 0usize;
        let tx = rusqlite::Transaction::new_unchecked(
            &self.conn,
            rusqlite::TransactionBehavior::Immediate,
        )?;
        {
            let mut stmt = tx.prepare("DELETE FROM catalog_feeds WHERE url = ?1")?;
            for url in urls {
                deleted += stmt.execute(params![url])?;
            }
        }
        tx.commit()?;
        Ok(deleted)
    }

    pub fn list_catalog(
        &self,
        category: Option<&str>,
        query: &str,
    ) -> Result<Vec<CatalogEntry>> {
        let mut sql = String::from(
            "SELECT id, title, url, site_url, category, description, tags, source, verified, source_kind, featured, popularity
             FROM catalog_feeds
             WHERE 1=1",
        );
        let mut dyn_params: Vec<rusqlite::types::Value> = Vec::new();
        if let Some(cat) = category
            && !cat.is_empty()
            && cat != "All"
        {
            sql.push_str(" AND category = ?");
            dyn_params.push(rusqlite::types::Value::Text(cat.to_string()));
        }
        let q = query.trim().trim_start_matches('#');
        if !q.is_empty() {
            let pat = format!("%{}%", q.to_lowercase());
            sql.push_str(
                " AND (lower(title) LIKE ? OR lower(description) LIKE ? OR lower(tags) LIKE ? OR lower(category) LIKE ? OR lower(url) LIKE ?)",
            );
            for _ in 0..5 {
                dyn_params.push(rusqlite::types::Value::Text(pat.clone()));
            }
        }
        sql.push_str(
            " ORDER BY featured DESC, popularity DESC, source = 'curated' DESC, title COLLATE NOCASE ASC",
        );

        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(dyn_params.iter()), |row| {
            let tags_raw: String = row.get(6)?;
            let tags = tags_raw
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect();
            let source_kind_raw: String = row.get(9)?;
            let featured_raw: i64 = row.get(10)?;
            let popularity_raw: i64 = row.get(11)?;
            Ok(CatalogEntry {
                id: row.get(0)?,
                title: row.get(1)?,
                url: row.get(2)?,
                site_url: row.get(3)?,
                category: row.get(4)?,
                description: row.get(5)?,
                tags,
                source: row.get(7)?,
                verified: row.get::<_, i64>(8)? != 0,
                source_kind: crate::models::CatalogSourceKind::from_str_lossy(&source_kind_raw),
                featured: featured_raw != 0,
                popularity: popularity_raw.clamp(0, 100) as u8,
            })
        })?;

        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn list_catalog_categories(&self) -> Result<Vec<(String, usize)>> {
        let mut stmt = self.conn.prepare(
            "SELECT category, COUNT(*) FROM catalog_feeds GROUP BY category ORDER BY category COLLATE NOCASE ASC",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)? as usize))
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    // --- Digests ---

    pub fn save_digest(&self, title: &str, content: &str, agent_name: &str) -> Result<DigestRecord> {
        self.save_digest_scoped(title, content, agent_name, &BriefScope::AllFeeds, BriefWindow::Today)
    }

    pub fn save_digest_scoped(
        &self,
        title: &str,
        content: &str,
        agent_name: &str,
        scope: &BriefScope,
        window: BriefWindow,
    ) -> Result<DigestRecord> {
        let now = Utc::now();
        let scope_str = scope.as_db_str();
        let window_str = window.as_db_str();
        self.conn.execute(
            "INSERT INTO digests (title, content, agent_name, created_at, scope, time_window)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![title, content, agent_name, now.to_rfc3339(), scope_str, window_str],
        )?;
        let id = self.conn.last_insert_rowid();
        Ok(DigestRecord {
            id,
            title: title.to_string(),
            content: content.to_string(),
            agent_name: agent_name.to_string(),
            created_at: now,
            scope: scope.clone(),
            window,
        })
    }

    pub fn list_digests(&self, limit: usize) -> Result<Vec<DigestRecord>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, title, content, agent_name, created_at, scope, time_window
             FROM digests ORDER BY created_at DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit as i64], |row| {
            let raw: String = row.get(4)?;
            let created_at = DateTime::parse_from_rfc3339(&raw)
                .map(|d| d.with_timezone(&Utc))
                .unwrap_or_else(|_| Utc::now());
            let scope_raw: String = row.get(5)?;
            let window_raw: String = row.get(6)?;
            Ok(DigestRecord {
                id: row.get(0)?,
                title: row.get(1)?,
                content: row.get(2)?,
                agent_name: row.get(3)?,
                created_at,
                scope: BriefScope::from_db_str(&scope_raw),
                window: BriefWindow::from_db_str(&window_raw),
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    // --- Coverage Comparisons Cache ---

    pub fn get_coverage_comparison(&self, cache_key: &str) -> Result<Option<CoverageComparison>> {
        let raw: Option<String> = self
            .conn
            .query_row(
                "SELECT comparison_json FROM coverage_comparisons WHERE cache_key = ?1",
                params![cache_key],
                |row| row.get(0),
            )
            .optional()?;
        match raw {
            Some(json) => {
                let parsed: CoverageComparison =
                    serde_json::from_str(&json).context("parsing cached coverage comparison")?;
                Ok(Some(parsed))
            }
            None => Ok(None),
        }
    }

    pub fn save_coverage_comparison(
        &self,
        cache_key: &str,
        primary_article_id: i64,
        comparison: &CoverageComparison,
    ) -> Result<()> {
        let json = serde_json::to_string(comparison)
            .context("serializing coverage comparison for cache")?;
        self.conn.execute(
            "INSERT OR REPLACE INTO coverage_comparisons (
                cache_key, primary_article_id, comparison_json, agent_name, created_at
             ) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                cache_key,
                primary_article_id,
                json,
                comparison.agent_name,
                comparison.generated_at.to_rfc3339(),
            ],
        )?;
        Ok(())
    }

    pub fn list_cached_coverage_keys(&self) -> Result<HashSet<String>> {
        let mut stmt = self
            .conn
            .prepare("SELECT cache_key FROM coverage_comparisons")?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
        let mut keys = HashSet::new();
        for r in rows {
            keys.insert(r?);
        }
        Ok(keys)
    }

    // --- Cross-feed bridges & tensions ---

    pub fn load_cross_feed_sense(&self, cache_key: &str) -> Result<Option<CrossFeedSense>> {
        let bridge_rows = {
            let mut stmt = self.conn.prepare(
                "SELECT article_ids, categories, headlines, sources, urls, relationship, insight, agent_name, created_at
                 FROM story_bridges WHERE cache_key = ?1 ORDER BY position ASC, id ASC",
            )?;
            let rows = stmt.query_map(params![cache_key], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, String>(5)?,
                    row.get::<_, String>(6)?,
                    row.get::<_, String>(7)?,
                    row.get::<_, String>(8)?,
                ))
            })?;
            let mut out = Vec::new();
            for row in rows {
                out.push(row?);
            }
            out
        };

        let tension_rows = {
            let mut stmt = self.conn.prepare(
                "SELECT topic, thesis_article_id, thesis_headline, thesis_source, thesis,
                        counter_article_id, counter_headline, counter_source, counter_argument,
                        agent_name, created_at
                 FROM story_tensions WHERE cache_key = ?1 ORDER BY position ASC, id ASC",
            )?;
            let rows = stmt.query_map(params![cache_key], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, i64>(5)?,
                    row.get::<_, String>(6)?,
                    row.get::<_, String>(7)?,
                    row.get::<_, String>(8)?,
                    row.get::<_, String>(9)?,
                    row.get::<_, String>(10)?,
                ))
            })?;
            let mut out = Vec::new();
            for row in rows {
                out.push(row?);
            }
            out
        };

        let mut bridges = Vec::new();
        let mut agent_name = String::new();
        let mut created_at: Option<DateTime<Utc>> = None;
        for (
            article_ids,
            categories,
            headlines,
            sources,
            urls,
            relationship,
            insight,
            agent,
            created,
        ) in bridge_rows
        {
            let Some(relationship) = BridgeRelationship::parse(&relationship) else {
                continue;
            };
            let insight = insight.trim();
            if insight.is_empty() {
                continue;
            }
            let articles = zip_bridge_refs(&article_ids, &categories, &headlines, &sources, &urls);
            if articles.len() < 2 {
                continue;
            }
            if agent_name.is_empty() {
                agent_name = agent;
                created_at = Some(parse_stored_time(&created));
            }
            bridges.push(StoryBridge {
                articles,
                relationship,
                insight: insight.to_string(),
            });
        }

        let mut tensions = Vec::new();
        for (
            topic,
            thesis_article_id,
            thesis_headline,
            thesis_source,
            thesis,
            counter_article_id,
            counter_headline,
            counter_source,
            counter_argument,
            agent,
            created,
        ) in tension_rows
        {
            let thesis = thesis.trim();
            let counter_argument = counter_argument.trim();
            if thesis.is_empty()
                || counter_argument.is_empty()
                || thesis_article_id == counter_article_id
            {
                continue;
            }
            if agent_name.is_empty() {
                agent_name = agent;
                created_at = Some(parse_stored_time(&created));
            }
            let topic = topic.trim();
            tensions.push(StoryTension {
                topic: if topic.is_empty() {
                    "Two angles".to_string()
                } else {
                    topic.to_string()
                },
                thesis_article_id,
                thesis_headline,
                thesis_source,
                thesis: thesis.to_string(),
                counter_article_id,
                counter_headline,
                counter_source,
                counter_argument: counter_argument.to_string(),
            });
        }

        if bridges.is_empty() && tensions.is_empty() {
            return Ok(None);
        }

        Ok(Some(CrossFeedSense {
            cache_key: cache_key.to_string(),
            bridges,
            tensions,
            agent_name,
            generated_at: created_at.unwrap_or_else(Utc::now),
        }))
    }

    pub fn save_cross_feed_sense(&self, sense: &CrossFeedSense) -> Result<()> {
        let tx = rusqlite::Transaction::new_unchecked(
            &self.conn,
            rusqlite::TransactionBehavior::Immediate,
        )?;
        tx.execute(
            "DELETE FROM story_bridges WHERE cache_key = ?1",
            params![sense.cache_key],
        )?;
        tx.execute(
            "DELETE FROM story_tensions WHERE cache_key = ?1",
            params![sense.cache_key],
        )?;
        let created_at = sense.generated_at.to_rfc3339();
        for (position, bridge) in sense.bridges.iter().enumerate() {
            let article_ids = bridge
                .articles
                .iter()
                .map(|article| article.article_id.to_string())
                .collect::<Vec<_>>()
                .join(",");
            let categories = pack_sense_fields(
                &bridge
                    .articles
                    .iter()
                    .map(|article| article.category.clone())
                    .collect::<Vec<_>>(),
            );
            let headlines = pack_sense_fields(
                &bridge
                    .articles
                    .iter()
                    .map(|article| article.headline.clone())
                    .collect::<Vec<_>>(),
            );
            let sources = pack_sense_fields(
                &bridge
                    .articles
                    .iter()
                    .map(|article| article.source_name.clone())
                    .collect::<Vec<_>>(),
            );
            let urls = pack_sense_fields(
                &bridge
                    .articles
                    .iter()
                    .map(|article| article.url.clone())
                    .collect::<Vec<_>>(),
            );
            let relationship = bridge.relationship.as_db_str();
            tx.execute(
                "INSERT INTO story_bridges (
                    cache_key, position, article_ids, categories, headlines, sources, urls,
                    relationship, insight, agent_name, created_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                params![
                    sense.cache_key,
                    position as i64,
                    article_ids,
                    categories,
                    headlines,
                    sources,
                    urls,
                    relationship,
                    bridge.insight,
                    sense.agent_name,
                    created_at,
                ],
            )?;
        }
        for (position, tension) in sense.tensions.iter().enumerate() {
            tx.execute(
                "INSERT INTO story_tensions (
                    cache_key, position, topic, thesis_article_id, thesis_headline, thesis_source,
                    thesis, counter_article_id, counter_headline, counter_source, counter_argument,
                    agent_name, created_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
                params![
                    sense.cache_key,
                    position as i64,
                    tension.topic,
                    tension.thesis_article_id,
                    tension.thesis_headline,
                    tension.thesis_source,
                    tension.thesis,
                    tension.counter_article_id,
                    tension.counter_headline,
                    tension.counter_source,
                    tension.counter_argument,
                    sense.agent_name,
                    created_at,
                ],
            )?;
        }
        tx.commit()?;
        Ok(())
    }
    // --- OPML Import / Export ---

    pub fn export_opml(&self) -> Result<String> {
        let feeds = self.list_feeds()?;
        let mut by_category: std::collections::BTreeMap<String, Vec<Feed>> =
            std::collections::BTreeMap::new();
        for f in feeds {
            by_category.entry(f.category.clone()).or_default().push(f);
        }

        let mut writer = Writer::new_with_indent(Vec::new(), b' ', 2);
        writer.write_event(Event::Decl(quick_xml::events::BytesDecl::new(
            "1.0",
            Some("UTF-8"),
            None,
        )))?;

        let mut opml = BytesStart::new("opml");
        opml.push_attribute(("version", "2.0"));
        writer.write_event(Event::Start(opml))?;

        writer.write_event(Event::Start(BytesStart::new("head")))?;
        writer.write_event(Event::Start(BytesStart::new("title")))?;
        writer.write_event(Event::Text(quick_xml::events::BytesText::new(
            "Omafeeds Subscriptions",
        )))?;
        writer.write_event(Event::End(BytesEnd::new("title")))?;
        writer.write_event(Event::End(BytesEnd::new("head")))?;

        writer.write_event(Event::Start(BytesStart::new("body")))?;
        for (category, cat_feeds) in by_category {
            let mut folder = BytesStart::new("outline");
            folder.push_attribute(("text", category.as_str()));
            folder.push_attribute(("title", category.as_str()));
            writer.write_event(Event::Start(folder))?;

            for feed in cat_feeds {
                let mut item = BytesStart::new("outline");
                item.push_attribute(("type", "rss"));
                item.push_attribute(("text", feed.title.as_str()));
                item.push_attribute(("title", feed.title.as_str()));
                item.push_attribute(("xmlUrl", feed.url.as_str()));
                if !feed.site_url.is_empty() {
                    item.push_attribute(("htmlUrl", feed.site_url.as_str()));
                }
                writer.write_event(Event::Empty(item))?;
            }

            writer.write_event(Event::End(BytesEnd::new("outline")))?;
        }
        writer.write_event(Event::End(BytesEnd::new("body")))?;
        writer.write_event(Event::End(BytesEnd::new("opml")))?;

        let xml = String::from_utf8(writer.into_inner()).context("encoding OPML UTF-8")?;
        Ok(xml)
    }

    pub fn import_opml(&self, xml: &str) -> Result<usize> {
        let mut reader = Reader::from_str(xml);
        let mut category_stack: Vec<String> = Vec::new();
        // Track whether each open `<outline>` element pushed a folder onto `category_stack`
        // so non-self-closing feed `<outline xmlUrl="..."></outline>` tags never pop a parent folder.
        let mut outline_pushed_folder: Vec<bool> = Vec::new();
        let mut count = 0usize;

        let tx = rusqlite::Transaction::new_unchecked(
            &self.conn,
            rusqlite::TransactionBehavior::Immediate,
        )?;

        loop {
            match reader.read_event() {
                Ok(Event::Start(ref e)) if e.name().as_ref().eq_ignore_ascii_case(b"outline") => {
                    let (xml_url, html_url, title, text) = extract_outline_attrs(e);
                    if let Some(feed_url) = xml_url {
                        outline_pushed_folder.push(false);
                        let cat = category_stack
                            .last()
                            .cloned()
                            .unwrap_or_else(|| "General".into());
                        let name = title
                            .or(text)
                            .filter(|s| !s.is_empty())
                            .unwrap_or_else(|| feed_url.clone());
                        self.add_feed(
                            &name,
                            &feed_url,
                            html_url.as_deref().unwrap_or(""),
                            &cat,
                            "",
                            None,
                        )?;
                        count += 1;
                    } else {
                        outline_pushed_folder.push(true);
                        let folder = title
                            .or(text)
                            .filter(|s| !s.is_empty())
                            .unwrap_or_else(|| "General".into());
                        category_stack.push(folder);
                    }
                }
                Ok(Event::Empty(ref e)) if e.name().as_ref().eq_ignore_ascii_case(b"outline") => {
                    let (xml_url, html_url, title, text) = extract_outline_attrs(e);
                    if let Some(feed_url) = xml_url {
                        let cat = category_stack
                            .last()
                            .cloned()
                            .unwrap_or_else(|| "General".into());
                        let name = title
                            .or(text)
                            .filter(|s| !s.is_empty())
                            .unwrap_or_else(|| feed_url.clone());
                        self.add_feed(
                            &name,
                            &feed_url,
                            html_url.as_deref().unwrap_or(""),
                            &cat,
                            "",
                            None,
                        )?;
                        count += 1;
                    }
                }
                Ok(Event::End(ref e)) if e.name().as_ref().eq_ignore_ascii_case(b"outline") => {
                    if outline_pushed_folder.pop() == Some(true) {
                        category_stack.pop();
                    }
                }
                Ok(Event::Eof) => break,
                Err(e) => return Err(anyhow::anyhow!("invalid OPML XML: {e}")),
                _ => {}
            }
        }
        tx.commit()?;
        Ok(count)
    }
}

fn extract_outline_attrs(
    e: &BytesStart<'_>,
) -> (Option<String>, Option<String>, Option<String>, Option<String>) {
    let mut xml_url = None;
    let mut html_url = None;
    let mut title = None;
    let mut text = None;
    for attr in e.attributes().flatten() {
        let key = String::from_utf8_lossy(attr.key.as_ref()).to_lowercase();
        let val = attr
            .unescape_value()
            .map(|v| v.trim().to_string())
            .unwrap_or_default();
        if val.is_empty() {
            continue;
        }
        match key.as_str() {
            "xmlurl" => xml_url = Some(val),
            "htmlurl" => html_url = Some(val),
            "title" => title = Some(val),
            "text" => text = Some(val),
            _ => {}
        }
    }
    (xml_url, html_url, title, text)
}

const SENSE_FIELD_SEP: char = '\u{1f}';

fn pack_sense_fields(parts: &[String]) -> String {
    parts
        .iter()
        .map(|part| part.replace(SENSE_FIELD_SEP, " "))
        .collect::<Vec<_>>()
        .join(&SENSE_FIELD_SEP.to_string())
}

fn unpack_sense_fields(raw: &str) -> Vec<String> {
    if raw.is_empty() {
        Vec::new()
    } else {
        raw.split(SENSE_FIELD_SEP)
            .map(|part| part.to_string())
            .collect()
    }
}

fn zip_bridge_refs(
    article_ids: &str,
    categories: &str,
    headlines: &str,
    sources: &str,
    urls: &str,
) -> Vec<BridgeArticleRef> {
    let categories = unpack_sense_fields(categories);
    let headlines = unpack_sense_fields(headlines);
    let sources = unpack_sense_fields(sources);
    let urls = unpack_sense_fields(urls);
    article_ids
        .split(',')
        .filter_map(|raw| raw.trim().parse::<i64>().ok())
        .enumerate()
        .map(|(index, article_id)| BridgeArticleRef {
            article_id,
            category: categories.get(index).cloned().unwrap_or_default(),
            headline: headlines.get(index).cloned().unwrap_or_default(),
            source_name: sources.get(index).cloned().unwrap_or_default(),
            url: urls.get(index).cloned().unwrap_or_default(),
        })
        .collect()
}

fn parse_stored_time(raw: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(raw)
        .map(|stamp| stamp.with_timezone(&Utc))
        .unwrap_or_else(|_| Utc::now())
}
