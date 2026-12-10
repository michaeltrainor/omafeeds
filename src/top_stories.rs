use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};

use crate::models::{DailyBriefEdition, NavTarget, SortOrder, truncate_clean};
use crate::storage::Storage;

pub const DEFAULT_TOP_STORIES_LIMIT: usize = 5;
const BREAKING_RECENT_MINUTES: i64 = 60;
const BREAKING_MERGED_HOURS: i64 = 6;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TopStoryCard {
    pub article_id: i64,
    pub source_name: String,
    pub headline: String,
    pub summary: String,
    pub merged_count: usize,
    pub extra_sources: usize,
    pub published_label: String,
    pub is_unread: bool,
    pub is_breaking: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TopStoriesSnapshot {
    pub schema_version: u32,
    pub updated_at: DateTime<Utc>,
    pub brief_generated_at: Option<DateTime<Utc>>,
    pub unread_count: usize,
    pub breaking_count: usize,
    pub has_breaking: bool,
    pub stories: Vec<TopStoryCard>,
}

/// Returns the default path for the Omarchy bar plugin's watched JSON snapshot:
/// `$XDG_STATE_HOME/omafeeds/bar-status.json` or `~/.local/state/omafeeds/bar-status.json`.
pub fn default_bar_status_path() -> PathBuf {
    if let Ok(state_home) = std::env::var("XDG_STATE_HOME") {
        let trimmed = state_home.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed)
                .join("omafeeds")
                .join("bar-status.json");
        }
    }
    dirs::home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".local")
        .join("state")
        .join("omafeeds")
        .join("bar-status.json")
}

/// Builds a top-stories snapshot (up to `limit` cards, default 5) from the latest
/// structured Daily Brief edition, falling back to recent unread/latest articles.
pub fn build_top_stories_snapshot(db: &Storage, limit: usize) -> Result<TopStoriesSnapshot> {
    let limit = limit.clamp(1, 10);
    let now = Utc::now();
    let recent_cutoff = now - Duration::minutes(BREAKING_RECENT_MINUTES);
    let merged_cutoff = now - Duration::hours(BREAKING_MERGED_HOURS);

    let counts = db.smart_counts()?;
    let recent_unread = db.count_recent_unread(recent_cutoff).unwrap_or(0);

    let latest_digest = db.list_digests(1).unwrap_or_default().into_iter().next();
    let mut brief_generated_at: Option<DateTime<Utc>> = None;
    let mut stories: Vec<TopStoryCard> = Vec::new();
    let mut seen_ids: HashSet<i64> = HashSet::new();

    if let Some(digest) = latest_digest
        && let Some(edition) = DailyBriefEdition::from_digest_content(&digest.content)
    {
        brief_generated_at = Some(digest.created_at);
        let candidates = edition
            .lead_story
            .into_iter()
            .chain(edition.top_stories.into_iter())
            .chain(edition.sections.into_iter().flat_map(|s| s.stories));

        for story in candidates {
            if stories.len() >= limit {
                break;
            }
            if story.article_id <= 0 || !seen_ids.insert(story.article_id) {
                continue;
            }
            let db_article = db.get_article_by_id(story.article_id).ok().flatten();
            let is_unread = db_article.as_ref().is_none_or(|a| !a.is_read);
            let extra_sources = story.also_covered_by.len();
            let merged_count = 1 + extra_sources;
            let published_at = db_article.as_ref().map(|a| a.published_at);
            let is_breaking = is_unread
                && published_at.is_some_and(|dt| {
                    dt >= recent_cutoff || (merged_count >= 2 && dt >= merged_cutoff)
                });

            let source_name = if !story.source_name.trim().is_empty() {
                story.source_name.trim().to_string()
            } else {
                db_article
                    .as_ref()
                    .map(|a| a.feed_title.clone())
                    .unwrap_or_else(|| "Omafeeds".into())
            };

            let published_label = if !story.published_label.trim().is_empty() {
                story.published_label.trim().to_string()
            } else {
                db_article
                    .as_ref()
                    .map(|a| a.relative_time())
                    .unwrap_or_default()
            };

            stories.push(TopStoryCard {
                article_id: story.article_id,
                source_name: truncate_clean(&source_name, 48),
                headline: truncate_clean(&story.headline, 160),
                summary: truncate_clean(&story.summary, 220),
                merged_count,
                extra_sources,
                published_label,
                is_unread,
                is_breaking,
            });
        }
    }

    // Fill any remaining slots from newest unread articles, then newest overall.
    if stories.len() < limit {
        let mut fallback = db
            .query_articles(&NavTarget::Unread, true, "", SortOrder::NewestFirst, limit * 2)
            .unwrap_or_default();
        if fallback.len() < limit {
            let all_recent = db
                .query_articles(
                    &NavTarget::AllArticles,
                    false,
                    "",
                    SortOrder::NewestFirst,
                    limit * 2,
                )
                .unwrap_or_default();
            fallback.extend(all_recent);
        }

        for article in fallback {
            if stories.len() >= limit {
                break;
            }
            if !seen_ids.insert(article.id) {
                continue;
            }
            let is_unread = !article.is_read;
            let is_breaking = is_unread && article.published_at >= recent_cutoff;
            stories.push(TopStoryCard {
                article_id: article.id,
                source_name: truncate_clean(&article.feed_title, 48),
                headline: truncate_clean(&article.title, 160),
                summary: article.excerpt(220),
                merged_count: 1,
                extra_sources: 0,
                published_label: article.relative_time(),
                is_unread,
                is_breaking,
            });
        }
    }

    let breaking_stories = stories.iter().filter(|s| s.is_breaking).count();
    let breaking_count = breaking_stories.max(recent_unread);

    Ok(TopStoriesSnapshot {
        schema_version: 1,
        updated_at: now,
        brief_generated_at,
        unread_count: counts.unread,
        breaking_count,
        has_breaking: breaking_count > 0,
        stories,
    })
}

/// Writes `snapshot` atomically via a temp file + rename so Quickshell's `FileView`
/// never observes a partial write.
pub fn write_snapshot_atomic(snapshot: &TopStoriesSnapshot, path: &Path) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("creating bar status directory {}", parent.display()))?;
    }
    let body = serde_json::to_string_pretty(snapshot).context("serializing top stories snapshot")?;
    let tmp_path = path.with_extension("json.tmp");
    fs::write(&tmp_path, body)
        .with_context(|| format!("writing temp bar status to {}", tmp_path.display()))?;
    fs::rename(&tmp_path, path)
        .with_context(|| format!("renaming bar status to {}", path.display()))?;
    Ok(())
}

/// Rebuilds the top-5 snapshot from `db` and persists it to the default bar status path.
pub fn refresh_bar_status_file(db: &Storage) -> Result<TopStoriesSnapshot> {
    let snapshot = build_top_stories_snapshot(db, DEFAULT_TOP_STORIES_LIMIT)?;
    write_snapshot_atomic(&snapshot, &default_bar_status_path())?;
    Ok(snapshot)
}
