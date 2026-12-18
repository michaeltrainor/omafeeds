use std::collections::{HashMap, HashSet};

use anyhow::{Context, Result, anyhow};
use chrono::{DateTime, Duration, Utc};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::agent::{extract_json_object, run_agent_prompt_with_schema};
use crate::config::UserSettings;
use crate::models::Article;
use crate::storage::Storage;

pub const DEFAULT_STORYLINES_WINDOW_DAYS: i64 = 14;
pub const DEFAULT_STORYLINES_ARTICLE_LIMIT: usize = 90;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum StorylineStage {
    #[default]
    News,
    Tech,
    Essay,
}

impl StorylineStage {
    pub fn label(&self) -> &'static str {
        match self {
            Self::News => "News",
            Self::Tech => "Tech",
            Self::Essay => "Essay",
        }
    }

    pub fn as_db_str(&self) -> &'static str {
        match self {
            Self::News => "news",
            Self::Tech => "tech",
            Self::Essay => "essay",
        }
    }

    pub fn from_db_str(raw: &str) -> Self {
        match raw.trim().to_lowercase().as_str() {
            "tech" | "technical" | "engineering" | "deep_dive" | "deep-dive" | "benchmark"
            | "architecture" => Self::Tech,
            "essay" | "analysis" | "opinion" | "commentary" | "reflection" | "longform"
            | "long_form" | "synthesis" => Self::Essay,
            _ => Self::News,
        }
    }

    pub fn all() -> [Self; 3] {
        [Self::News, Self::Tech, Self::Essay]
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct StorylineArticle {
    pub storyline_id: i64,
    pub article_id: i64,
    pub stage: StorylineStage,
    pub milestone_note: String,
    pub added_at: DateTime<Utc>,
    pub title: String,
    pub feed_title: String,
    pub url: String,
    pub published_at: DateTime<Utc>,
    pub is_read: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Storyline {
    pub id: i64,
    pub slug: String,
    pub title: String,
    pub topic_summary: String,
    pub delta_summary: String,
    pub is_pinned: bool,
    pub first_seen_at: DateTime<Utc>,
    pub last_updated_at: DateTime<Utc>,
    pub agent_name: String,
    pub articles: Vec<StorylineArticle>,
}

impl Storyline {
    pub fn stage_counts(&self) -> (usize, usize, usize) {
        let mut news = 0usize;
        let mut tech = 0usize;
        let mut essay = 0usize;
        for a in &self.articles {
            match a.stage {
                StorylineStage::News => news += 1,
                StorylineStage::Tech => tech += 1,
                StorylineStage::Essay => essay += 1,
            }
        }
        (news, tech, essay)
    }

    pub fn unread_count(&self) -> usize {
        self.articles.iter().filter(|a| !a.is_read).count()
    }

    pub fn span_label(&self) -> String {
        let first = self
            .articles
            .first()
            .map(|a| a.published_at)
            .unwrap_or(self.first_seen_at);
        let last = self
            .articles
            .last()
            .map(|a| a.published_at)
            .unwrap_or(self.last_updated_at);
        let days = last.signed_duration_since(first).num_days().max(0);
        if days == 0 {
            first.format("%b %d").to_string()
        } else {
            format!("{} → {} ({}d)", first.format("%b %d"), last.format("%b %d"), days)
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct StorylineArticleLink {
    pub article_id: i64,
    pub stage: StorylineStage,
    pub milestone_note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct StorylineUpdate {
    pub existing_storyline_id: Option<i64>,
    pub slug: String,
    pub title: String,
    pub topic_summary: String,
    pub delta_summary: String,
    pub articles: Vec<StorylineArticleLink>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct StorylineExtraction {
    pub storylines: Vec<StorylineUpdate>,
}

pub fn normalize_storyline_slug(raw: &str, fallback_title: &str) -> String {
    let source = if raw.trim().is_empty() {
        fallback_title
    } else {
        raw
    };
    let mut slug = String::new();
    let mut prev_dash = false;
    for ch in source.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash && !slug.is_empty() {
            slug.push('-');
            prev_dash = true;
        }
    }
    let trimmed = slug.trim_matches('-').to_string();
    if trimmed.is_empty() {
        "storyline".to_string()
    } else {
        trimmed
    }
}

// --- SQLite Persistence (impl Storage) ---

impl Storage {
    pub(crate) fn init_storylines_schema(&self) -> Result<()> {
        self.conn.execute_batch(
            "
            CREATE TABLE IF NOT EXISTS storylines (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                slug TEXT NOT NULL UNIQUE,
                title TEXT NOT NULL,
                topic_summary TEXT NOT NULL DEFAULT '',
                delta_summary TEXT NOT NULL DEFAULT '',
                is_pinned INTEGER NOT NULL DEFAULT 0,
                first_seen_at TEXT NOT NULL,
                last_updated_at TEXT NOT NULL,
                agent_name TEXT NOT NULL DEFAULT ''
            );

            CREATE INDEX IF NOT EXISTS idx_storylines_pinned_updated
                ON storylines(is_pinned DESC, last_updated_at DESC);

            CREATE TABLE IF NOT EXISTS storyline_articles (
                storyline_id INTEGER NOT NULL REFERENCES storylines(id) ON DELETE CASCADE,
                article_id INTEGER NOT NULL REFERENCES articles(id) ON DELETE CASCADE,
                stage TEXT NOT NULL DEFAULT 'news',
                milestone_note TEXT NOT NULL DEFAULT '',
                added_at TEXT NOT NULL,
                PRIMARY KEY (storyline_id, article_id)
            );

            CREATE INDEX IF NOT EXISTS idx_storyline_articles_storyline
                ON storyline_articles(storyline_id, added_at ASC);
            CREATE INDEX IF NOT EXISTS idx_storyline_articles_aid
                ON storyline_articles(article_id);
            ",
        )?;
        Ok(())
    }

    pub fn list_storylines(&self) -> Result<Vec<Storyline>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, slug, title, topic_summary, delta_summary, is_pinned,
                    first_seen_at, last_updated_at, agent_name
             FROM storylines
             ORDER BY is_pinned DESC, last_updated_at DESC, id DESC",
        )?;
        let rows = stmt.query_map([], |row| {
            let first_raw: String = row.get(6)?;
            let last_raw: String = row.get(7)?;
            let first_seen_at = DateTime::parse_from_rfc3339(&first_raw)
                .map(|d| d.with_timezone(&Utc))
                .unwrap_or_else(|_| Utc::now());
            let last_updated_at = DateTime::parse_from_rfc3339(&last_raw)
                .map(|d| d.with_timezone(&Utc))
                .unwrap_or_else(|_| Utc::now());
            Ok(Storyline {
                id: row.get(0)?,
                slug: row.get(1)?,
                title: row.get(2)?,
                topic_summary: row.get(3)?,
                delta_summary: row.get(4)?,
                is_pinned: row.get::<_, i64>(5)? != 0,
                first_seen_at,
                last_updated_at,
                agent_name: row.get(8)?,
                articles: Vec::new(),
            })
        })?;

        let mut storylines = Vec::new();
        for r in rows {
            storylines.push(r?);
        }

        if storylines.is_empty() {
            return Ok(storylines);
        }

        let mut art_stmt = self.conn.prepare(
            "SELECT
                sa.storyline_id, sa.article_id, sa.stage, sa.milestone_note, sa.added_at,
                a.title, f.title, a.url, a.published_at, a.is_read
             FROM storyline_articles sa
             JOIN articles a ON a.id = sa.article_id
             JOIN feeds f ON f.id = a.feed_id
             ORDER BY datetime(a.published_at) ASC, sa.added_at ASC",
        )?;
        let art_rows = art_stmt.query_map([], |row| {
            let stage_raw: String = row.get(2)?;
            let added_raw: String = row.get(4)?;
            let pub_raw: String = row.get(8)?;
            let added_at = DateTime::parse_from_rfc3339(&added_raw)
                .map(|d| d.with_timezone(&Utc))
                .unwrap_or_else(|_| Utc::now());
            let published_at = DateTime::parse_from_rfc3339(&pub_raw)
                .map(|d| d.with_timezone(&Utc))
                .unwrap_or(added_at);
            Ok(StorylineArticle {
                storyline_id: row.get(0)?,
                article_id: row.get(1)?,
                stage: StorylineStage::from_db_str(&stage_raw),
                milestone_note: row.get(3)?,
                added_at,
                title: row.get(5)?,
                feed_title: row.get(6)?,
                url: row.get(7)?,
                published_at,
                is_read: row.get::<_, i64>(9)? != 0,
            })
        })?;

        let mut by_storyline: HashMap<i64, Vec<StorylineArticle>> = HashMap::new();
        for r in art_rows {
            let item = r?;
            by_storyline
                .entry(item.storyline_id)
                .or_default()
                .push(item);
        }

        for s in &mut storylines {
            if let Some(items) = by_storyline.remove(&s.id) {
                s.articles = items;
            }
        }

        Ok(storylines)
    }

    pub fn get_storyline(&self, storyline_id: i64) -> Result<Option<Storyline>> {
        let storyline = self
            .conn
            .query_row(
                "SELECT id, slug, title, topic_summary, delta_summary, is_pinned,
                        first_seen_at, last_updated_at, agent_name
                 FROM storylines WHERE id = ?1",
                params![storyline_id],
                |row| {
                    let first_raw: String = row.get(6)?;
                    let last_raw: String = row.get(7)?;
                    let first_seen_at = DateTime::parse_from_rfc3339(&first_raw)
                        .map(|d| d.with_timezone(&Utc))
                        .unwrap_or_else(|_| Utc::now());
                    let last_updated_at = DateTime::parse_from_rfc3339(&last_raw)
                        .map(|d| d.with_timezone(&Utc))
                        .unwrap_or_else(|_| Utc::now());
                    Ok(Storyline {
                        id: row.get(0)?,
                        slug: row.get(1)?,
                        title: row.get(2)?,
                        topic_summary: row.get(3)?,
                        delta_summary: row.get(4)?,
                        is_pinned: row.get::<_, i64>(5)? != 0,
                        first_seen_at,
                        last_updated_at,
                        agent_name: row.get(8)?,
                        articles: Vec::new(),
                    })
                },
            )
            .optional()?;
        let Some(mut s) = storyline else {
            return Ok(None);
        };
        let mut art_stmt = self.conn.prepare(
            "SELECT sa.storyline_id, sa.article_id, f.title, a.title, a.url,
                    a.published_at, a.is_read, sa.stage, sa.milestone_note, sa.added_at
             FROM storyline_articles sa
             JOIN articles a ON a.id = sa.article_id
             JOIN feeds f ON f.id = a.feed_id
             WHERE sa.storyline_id = ?1
             ORDER BY a.published_at ASC, a.id ASC",
        )?;
        let rows = art_stmt.query_map(params![storyline_id], |row| {
            let pub_raw: String = row.get(5)?;
            let added_raw: String = row.get(9)?;
            let stage_raw: String = row.get(7)?;
            let published_at = DateTime::parse_from_rfc3339(&pub_raw)
                .map(|d| d.with_timezone(&Utc))
                .unwrap_or_else(|_| Utc::now());
            let added_at = DateTime::parse_from_rfc3339(&added_raw)
                .map(|d| d.with_timezone(&Utc))
                .unwrap_or_else(|_| Utc::now());
            Ok(StorylineArticle {
                storyline_id: row.get(0)?,
                article_id: row.get(1)?,
                feed_title: row.get(2)?,
                title: row.get(3)?,
                url: row.get(4)?,
                published_at,
                is_read: row.get::<_, i64>(6)? != 0,
                stage: StorylineStage::from_db_str(&stage_raw),
                milestone_note: row.get(8)?,
                added_at,
            })
        })?;
        for r in rows {
            s.articles.push(r?);
        }
        Ok(Some(s))
    }

    pub fn set_storyline_pinned(&self, storyline_id: i64, pinned: bool) -> Result<bool> {
        self.conn.execute(
            "UPDATE storylines SET is_pinned = ?1 WHERE id = ?2",
            params![i64::from(pinned), storyline_id],
        )?;
        let val: Option<i64> = self
            .conn
            .query_row(
                "SELECT is_pinned FROM storylines WHERE id = ?1",
                params![storyline_id],
                |r| r.get(0),
            )
            .optional()?;
        Ok(val.unwrap_or(0) != 0)
    }

    pub fn toggle_storyline_pinned(&self, storyline_id: i64) -> Result<bool> {
        self.conn.execute(
            "UPDATE storylines SET is_pinned = CASE WHEN is_pinned = 0 THEN 1 ELSE 0 END WHERE id = ?1",
            params![storyline_id],
        )?;
        let val: i64 = self.conn.query_row(
            "SELECT is_pinned FROM storylines WHERE id = ?1",
            params![storyline_id],
            |r| r.get(0),
        )?;
        Ok(val != 0)
    }

    pub fn delete_storyline(&self, storyline_id: i64) -> Result<()> {
        self.conn.execute(
            "DELETE FROM storylines WHERE id = ?1",
            params![storyline_id],
        )?;
        Ok(())
    }

    pub fn query_articles_for_storylines(&self, days: i64, limit: usize) -> Result<Vec<Article>> {
        let days = days.clamp(1, 90);
        let cutoff = (Utc::now() - Duration::days(days)).to_rfc3339();
        let mut stmt = self.conn.prepare(
            "SELECT
                a.id, a.feed_id, f.title, f.category, a.guid, a.title, a.url, a.author,
                a.summary, a.content_html, a.content_text, a.image_url, a.published_at,
                a.is_read, a.is_starred, a.is_read_later, a.ai_summary, a.ai_takeaways,
                a.full_content_html, a.full_content_text, a.full_image_url, a.full_fetched_at
             FROM articles a
             JOIN feeds f ON f.id = a.feed_id
             WHERE datetime(a.published_at) >= datetime(?1)
             ORDER BY datetime(a.published_at) DESC
             LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![cutoff, limit as i64], |row| {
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

    /// Upserts a batch of extracted/updated storylines and their linked chronological articles
    /// in a single transaction. Existing storylines preserve `is_pinned` and `first_seen_at`.
    pub fn apply_storyline_extraction(
        &self,
        extraction: &StorylineExtraction,
        agent_name: &str,
    ) -> Result<Vec<i64>> {
        let now = Utc::now().to_rfc3339();
        let tx = rusqlite::Transaction::new_unchecked(
            &self.conn,
            rusqlite::TransactionBehavior::Immediate,
        )?;
        let mut affected_ids = Vec::new();

        for update in &extraction.storylines {
            let title = update.title.trim();
            if title.is_empty() {
                continue;
            }
            let slug = normalize_storyline_slug(&update.slug, title);

            // Resolve existing storyline by explicit ID first, then by slug.
            let existing_id: Option<i64> = if let Some(eid) = update.existing_storyline_id {
                tx.query_row(
                    "SELECT id FROM storylines WHERE id = ?1",
                    params![eid],
                    |r| r.get(0),
                )
                .optional()?
            } else {
                None
            }
            .or_else(|| {
                tx.query_row(
                    "SELECT id FROM storylines WHERE slug = ?1",
                    params![slug],
                    |r| r.get(0),
                )
                .optional()
                .ok()
                .flatten()
            });

            let storyline_id = if let Some(id) = existing_id {
                let mut added_new_link = false;
                for link in &update.articles {
                    let already: i64 = tx.query_row(
                        "SELECT COUNT(*) FROM storyline_articles WHERE storyline_id = ?1 AND article_id = ?2",
                        params![id, link.article_id],
                        |r| r.get(0),
                    )?;
                    if already == 0 {
                        let exists: i64 = tx.query_row(
                            "SELECT COUNT(*) FROM articles WHERE id = ?1",
                            params![link.article_id],
                            |r| r.get(0),
                        )?;
                        if exists > 0 {
                            added_new_link = true;
                            break;
                        }
                    }
                }
                tx.execute(
                    "UPDATE storylines SET
                        title = ?1,
                        topic_summary = CASE WHEN ?2 != '' THEN ?2 ELSE topic_summary END,
                        delta_summary = CASE WHEN ?3 != '' THEN ?3 ELSE delta_summary END,
                        last_updated_at = CASE WHEN ?4 != 0 THEN ?5 ELSE last_updated_at END,
                        agent_name = ?6
                     WHERE id = ?7",
                    params![
                        title,
                        update.topic_summary.trim(),
                        update.delta_summary.trim(),
                        i64::from(added_new_link || !update.delta_summary.trim().is_empty()),
                        now,
                        agent_name,
                        id
                    ],
                )?;
                id
            } else {
                tx.execute(
                    "INSERT INTO storylines (
                        slug, title, topic_summary, delta_summary, is_pinned,
                        first_seen_at, last_updated_at, agent_name
                     ) VALUES (?1, ?2, ?3, ?4, 0, ?5, ?5, ?6)",
                    params![
                        slug,
                        title,
                        update.topic_summary.trim(),
                        update.delta_summary.trim(),
                        now,
                        agent_name
                    ],
                )?;
                tx.last_insert_rowid()
            };

            let mut link_stmt = tx.prepare(
                "INSERT INTO storyline_articles (
                    storyline_id, article_id, stage, milestone_note, added_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(storyline_id, article_id) DO UPDATE SET
                    stage = excluded.stage,
                    milestone_note = CASE
                        WHEN excluded.milestone_note != '' THEN excluded.milestone_note
                        ELSE storyline_articles.milestone_note
                    END",
            )?;

            for link in &update.articles {
                // Only link articles that actually exist in the database.
                let exists: i64 = tx.query_row(
                    "SELECT COUNT(*) FROM articles WHERE id = ?1",
                    params![link.article_id],
                    |r| r.get(0),
                )?;
                if exists == 0 {
                    continue;
                }
                link_stmt.execute(params![
                    storyline_id,
                    link.article_id,
                    link.stage.as_db_str(),
                    link.milestone_note.trim(),
                    now,
                ])?;
            }

            affected_ids.push(storyline_id);
        }

        tx.commit()?;
        Ok(affected_ids)
    }
}

// --- Structured Grok --json-schema Extraction & Update Workflow ---

pub const STORYLINES_JSON_SCHEMA: &str = r#"{"type":"object","properties":{"storylines":{"type":"array","items":{"type":"object","properties":{"existing_storyline_id":{"type":["integer","null"]},"slug":{"type":"string"},"title":{"type":"string"},"topic_summary":{"type":"string"},"delta_summary":{"type":"string"},"articles":{"type":"array","items":{"type":"object","properties":{"article_id":{"type":"integer"},"stage":{"type":"string","enum":["news","tech","essay"]},"milestone_note":{"type":"string"}},"required":["article_id","stage","milestone_note"],"additionalProperties":false}}},"required":["existing_storyline_id","slug","title","topic_summary","delta_summary","articles"],"additionalProperties":false}}},"required":["storylines"],"additionalProperties":false}"#;

#[derive(Debug, Deserialize)]
struct RawStorylinesResponse {
    #[serde(default)]
    storylines: Vec<RawStorylineUpdate>,
}

#[derive(Debug, Deserialize)]
struct RawStorylineUpdate {
    #[serde(default)]
    existing_storyline_id: Option<i64>,
    #[serde(default)]
    slug: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    topic_summary: String,
    #[serde(default)]
    delta_summary: String,
    #[serde(default)]
    articles: Vec<RawStorylineArticleLink>,
}

#[derive(Debug, Deserialize)]
struct RawStorylineArticleLink {
    article_id: i64,
    #[serde(default)]
    stage: String,
    #[serde(default)]
    milestone_note: String,
}

/// Builds the structured extraction/update prompt that threads recent articles into existing
/// or newly discovered multi-day/week Storylines and computes "What changed since last week".
pub fn build_storylines_prompt(
    existing: &[Storyline],
    recent_articles: &[Article],
    window_days: i64,
) -> String {
    let mut existing_block = String::new();
    if existing.is_empty() {
        existing_block.push_str("(None tracked yet — identify 3 to 6 major multi-day storylines from the articles below.)\n");
    } else {
        for s in existing.iter().take(20) {
            let linked_ids: Vec<String> = s
                .articles
                .iter()
                .map(|a| a.article_id.to_string())
                .collect();
            existing_block.push_str(&format!(
                "- [storyline_id={} | slug={} | pinned={}] {}\n  Overview: {}\n  Previous delta: {}\n  Linked article IDs: [{}]\n",
                s.id,
                s.slug,
                if s.is_pinned { "yes" } else { "no" },
                s.title,
                s.topic_summary,
                s.delta_summary,
                linked_ids.join(", ")
            ));
        }
    }

    let sample = &recent_articles[..recent_articles.len().min(DEFAULT_STORYLINES_ARTICLE_LIMIT)];
    let mut articles_block = String::new();
    for a in sample {
        articles_block.push_str(&format!(
            "[id={}] [{} | {} | {}] {} — {}\n",
            a.id,
            a.published_at.format("%Y-%m-%d"),
            a.feed_title,
            a.feed_category,
            a.title,
            a.excerpt(150)
        ));
    }

    format!(
        "You are a senior intelligence editor maintaining \"Living Storylines\" — longitudinal, multi-day/week narrative arcs across the user's RSS feeds over the past {window_days} days.\n\
Do NOT run shell commands, curl, or other tools.\n\n\
INSTRUCTIONS:\n\
1. Thread related articles into ongoing Storylines that evolve over days and weeks (e.g., breaking News -> Technical deep-dive -> long-form Essay/synthesis).\n\
2. When recent articles continue an already-tracked Storyline below, reuse its exact `existing_storyline_id` and `slug`, attach the new/relevant `article_id`s, and update `delta_summary`.\n\
3. When 2 or more articles form a distinct new multi-day arc not covered by existing Storylines, create a new entry with `existing_storyline_id: null` and a concise lowercase kebab-case `slug`.\n\
4. Classify each linked article's `stage` as one of:\n\
   - `news`: breaking announcement, release, policy event, or initial report\n\
   - `tech`: technical deep dive, architecture, benchmarks, code/engineering breakdown\n\
   - `essay`: long-form analysis, critique, cultural reflection, or synthesis\n\
5. For each storyline, write `delta_summary` answering \"What changed since last week\" in 1-2 crisp, concrete sentences focusing on new developments, shifted consensus, or emerging technical reality.\n\
6. For each linked article, write a concise 1-sentence `milestone_note` explaining how that piece advanced the storyline.\n\
7. Every `article_id` MUST come verbatim from the `[id=...]` list below. Return ONLY valid JSON matching the schema.\n\n\
EXISTING TRACKED STORYLINES:\n{existing_block}\n\
RECENT ARTICLES (past {window_days} days):\n{articles_block}"
    )
}

/// Invokes the active Omarchy agent with `STORYLINES_JSON_SCHEMA` to thread recent articles into
/// existing or new Storylines and compute longitudinal delta summaries.
pub fn run_storylines_update(
    settings: &UserSettings,
    existing: &[Storyline],
    articles: &[Article],
    window_days: i64,
) -> Result<(String, StorylineExtraction)> {
    if articles.is_empty() {
        return Err(anyhow!(
            "No recent articles available to build Living Storylines."
        ));
    }
    let prompt = build_storylines_prompt(existing, articles, window_days);
    let (agent_id, raw) =
        run_agent_prompt_with_schema(settings, &prompt, Some(STORYLINES_JSON_SCHEMA))?;
    let extraction = parse_storylines_json(&raw, articles, existing)?;
    Ok((agent_id, extraction))
}

/// Parses and validates a structured `StorylineExtraction` from an agent response (supporting
/// Grok's `--output-format json --json-schema` envelope, direct JSON, or markdown-fenced JSON).
pub fn parse_storylines_json(
    raw: &str,
    valid_articles: &[Article],
    existing: &[Storyline],
) -> Result<StorylineExtraction> {
    let parsed = extract_raw_storylines(raw)?;
    let valid_article_ids: HashSet<i64> = valid_articles.iter().map(|a| a.id).collect();
    let existing_by_id: HashMap<i64, &Storyline> = existing.iter().map(|s| (s.id, s)).collect();

    let mut out = Vec::new();
    let mut seen_slugs: HashSet<String> = HashSet::new();

    for item in parsed.storylines {
        let title = item.title.trim().to_string();
        if title.is_empty() {
            continue;
        }
        let existing_id = item
            .existing_storyline_id
            .filter(|id| existing_by_id.contains_key(id));
        let slug = if let Some(eid) = existing_id {
            existing_by_id
                .get(&eid)
                .map(|s| s.slug.clone())
                .unwrap_or_else(|| normalize_storyline_slug(&item.slug, &title))
        } else {
            normalize_storyline_slug(&item.slug, &title)
        };

        if !seen_slugs.insert(slug.clone()) {
            continue;
        }

        let mut seen_art_ids: HashSet<i64> = HashSet::new();
        let mut links = Vec::new();
        for link in item.articles {
            if !valid_article_ids.contains(&link.article_id) {
                continue;
            }
            if !seen_art_ids.insert(link.article_id) {
                continue;
            }
            links.push(StorylineArticleLink {
                article_id: link.article_id,
                stage: StorylineStage::from_db_str(&link.stage),
                milestone_note: link.milestone_note.trim().to_string(),
            });
        }

        if links.is_empty() && existing_id.is_none() {
            continue;
        }

        out.push(StorylineUpdate {
            existing_storyline_id: existing_id,
            slug,
            title,
            topic_summary: item.topic_summary.trim().to_string(),
            delta_summary: item.delta_summary.trim().to_string(),
            articles: links,
        });
    }

    if out.is_empty() {
        return Err(anyhow!(
            "Storylines response did not reference any valid articles from your feeds"
        ));
    }

    Ok(StorylineExtraction { storylines: out })
}

fn extract_raw_storylines(raw: &str) -> Result<RawStorylinesResponse> {
    let trimmed = raw.trim();
    if let Ok(value) = serde_json::from_str::<serde_json::Value>(trimmed)
        && let Some(resp) = extract_storylines_from_value(&value)?
    {
        return Ok(resp);
    }

    if let Some(obj_slice) = extract_json_object(trimmed)
        && let Ok(value) = serde_json::from_str::<serde_json::Value>(obj_slice)
        && let Some(resp) = extract_storylines_from_value(&value)?
    {
        return Ok(resp);
    }

    Err(anyhow!(
        "Agent response did not contain a valid structured Living Storylines JSON object"
    ))
}

fn extract_storylines_from_value(
    value: &serde_json::Value,
) -> Result<Option<RawStorylinesResponse>> {
    match value {
        serde_json::Value::Object(map) => {
            if map.get("is_error").and_then(|v| v.as_bool()) == Some(true) {
                let msg = map
                    .get("result")
                    .or_else(|| map.get("text"))
                    .or_else(|| map.get("error"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("unknown agent error");
                return Err(anyhow!("Agent returned an error: {msg}"));
            }
            if map.contains_key("storylines") {
                let resp: RawStorylinesResponse = serde_json::from_value(value.clone())
                    .context("parsing living storylines JSON")?;
                return Ok(Some(resp));
            }
            for key in ["structured_output", "structuredOutput"] {
                if let Some(inner) = map.get(key)
                    && !inner.is_null()
                    && let Some(resp) = extract_storylines_from_value(inner)?
                {
                    return Ok(Some(resp));
                }
            }
            for key in ["result", "text"] {
                if let Some(text) = map.get(key).and_then(|v| v.as_str())
                    && !text.trim().is_empty()
                    && let Ok(resp) = extract_raw_storylines(text)
                {
                    return Ok(Some(resp));
                }
            }
            Ok(None)
        }
        serde_json::Value::String(text) => {
            if text.trim().is_empty() {
                return Ok(None);
            }
            match extract_raw_storylines(text) {
                Ok(resp) => Ok(Some(resp)),
                Err(_) => Ok(None),
            }
        }
        _ => Ok(None),
    }
}
