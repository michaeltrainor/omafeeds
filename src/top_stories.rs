use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result};
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};

use crate::config::UserSettings;
use crate::models::{BriefScope, DailyBriefEdition, NavTarget, SortOrder, truncate_clean};
use crate::signals::{is_article_muted, is_brief_story_muted, matches_keyword};
use crate::storage::Storage;

pub const DEFAULT_TOP_STORIES_LIMIT: usize = 5;
pub const PLUGIN_ID: &str = "mtd3v.omafeeds";
pub const LEGACY_PLUGIN_ID: &str = "mtd3v.omafeed";

const BREAKING_RECENT_MINUTES: i64 = 60;
const BREAKING_MERGED_HOURS: i64 = 6;

const PLUGIN_MANIFEST: &str = include_str!("../plugins/omarchy-omafeeds/manifest.json");
const PLUGIN_BAR_WIDGET: &str = include_str!("../plugins/omarchy-omafeeds/BarWidget.qml");
const PLUGIN_BRIEF_MODEL: &str = include_str!("../plugins/omarchy-omafeeds/BriefModel.js");
const PLUGIN_PLAIN_TEXT: &str = include_str!("../plugins/omarchy-omafeeds/PlainText.qml");
const PLUGIN_I18N_EN: &str = include_str!("../plugins/omarchy-omafeeds/i18n/en.json");

const PLUGIN_FILES: &[(&str, &str)] = &[
    ("manifest.json", PLUGIN_MANIFEST),
    ("BarWidget.qml", PLUGIN_BAR_WIDGET),
    ("BriefModel.js", PLUGIN_BRIEF_MODEL),
    ("PlainText.qml", PLUGIN_PLAIN_TEXT),
    ("i18n/en.json", PLUGIN_I18N_EN),
];

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BarPluginDisplayPrefs {
    #[serde(default = "default_true")]
    pub show_unread_badge: bool,
    #[serde(default = "default_true")]
    pub highlight_breaking: bool,
    #[serde(default = "default_true")]
    pub show_summaries: bool,
}

impl Default for BarPluginDisplayPrefs {
    fn default() -> Self {
        Self {
            show_unread_badge: true,
            highlight_breaking: true,
            show_summaries: true,
        }
    }
}

impl From<&UserSettings> for BarPluginDisplayPrefs {
    fn from(settings: &UserSettings) -> Self {
        Self {
            show_unread_badge: settings.bar_plugin_show_unread_badge,
            highlight_breaking: settings.bar_plugin_highlight_breaking,
            show_summaries: settings.bar_plugin_show_summaries,
        }
    }
}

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
    #[serde(default)]
    pub display: BarPluginDisplayPrefs,
    pub stories: Vec<TopStoryCard>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BarPluginStatus {
    pub omarchy_available: bool,
    pub installed: bool,
    pub up_to_date: bool,
    pub enabled: bool,
    pub active_on_bar: bool,
    pub legacy_present: bool,
    pub install_dir: PathBuf,
}

impl Default for BarPluginStatus {
    fn default() -> Self {
        Self {
            omarchy_available: false,
            installed: false,
            up_to_date: false,
            enabled: false,
            active_on_bar: false,
            legacy_present: false,
            install_dir: bar_plugin_install_dir(),
        }
    }
}

/// Returns the Omarchy plugins root directory:
/// `$XDG_CONFIG_HOME/omarchy/plugins` or `~/.config/omarchy/plugins`.
pub fn omarchy_plugins_dir() -> PathBuf {
    if let Ok(config_home) = std::env::var("XDG_CONFIG_HOME") {
        let trimmed = config_home.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed).join("omarchy").join("plugins");
        }
    }
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("omarchy")
        .join("plugins")
}

/// Returns the install directory for the Omafeeds Omarchy top-bar plugin.
pub fn bar_plugin_install_dir() -> PathBuf {
    omarchy_plugins_dir().join(PLUGIN_ID)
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
    build_top_stories_snapshot_with_prefs(db, limit, BarPluginDisplayPrefs::default(), &[], &[])
}

/// Builds a top-stories snapshot using the user's configured story count and display preferences.
pub fn build_top_stories_snapshot_with_settings(
    db: &Storage,
    settings: &UserSettings,
) -> Result<TopStoriesSnapshot> {
    let limit = settings.bar_plugin_story_count.clamp(1, 10);
    build_top_stories_snapshot_with_prefs(
        db,
        limit,
        BarPluginDisplayPrefs::from(settings),
        &settings.watchlist_topics,
        &settings.mute_keywords,
    )
}

/// Same as [`build_top_stories_snapshot_with_settings`], with an explicit card limit.
pub fn build_top_stories_snapshot_with_settings_and_limit(
    db: &Storage,
    settings: &UserSettings,
    limit: usize,
) -> Result<TopStoriesSnapshot> {
    build_top_stories_snapshot_with_prefs(
        db,
        limit,
        BarPluginDisplayPrefs::from(settings),
        &settings.watchlist_topics,
        &settings.mute_keywords,
    )
}

fn card_is_breaking(
    is_unread: bool,
    published_at: Option<DateTime<Utc>>,
    merged_count: usize,
    texts: &[String],
    watchlist: &[String],
    now: DateTime<Utc>,
) -> bool {
    if !is_unread {
        return false;
    }
    let Some(published_at) = published_at else {
        return false;
    };
    let recent = published_at >= now - Duration::minutes(BREAKING_RECENT_MINUTES);
    let merged_window = published_at >= now - Duration::hours(BREAKING_MERGED_HOURS);
    if merged_count >= 2 && merged_window {
        return true;
    }
    recent
        && watchlist.iter().any(|topic| {
            texts
                .iter()
                .any(|text| matches_keyword(text, topic))
        })
}

fn build_top_stories_snapshot_with_prefs(
    db: &Storage,
    limit: usize,
    display: BarPluginDisplayPrefs,
    watchlist: &[String],
    mute_keywords: &[String],
) -> Result<TopStoriesSnapshot> {
    let limit = limit.clamp(1, 10);
    let now = Utc::now();

    let attention_unread = if mute_keywords.is_empty() {
        db.attention_unread_count().unwrap_or(0)
    } else {
        db.filtered_library(mute_keywords)
            .map(|(counts, _)| counts.unread)
            .unwrap_or_else(|_| db.attention_unread_count().unwrap_or(0))
    };

    // Prefer the latest global (AllFeeds) structured brief created within 36 hours
    // so stale or single-category digests don't hijack the top bar.
    let latest_global_brief = db
        .list_digests(6)
        .unwrap_or_default()
        .into_iter()
        .find_map(|digest| {
            let fresh = digest.created_at >= now - Duration::hours(36);
            let edition = DailyBriefEdition::from_digest_content(&digest.content)?;
            if fresh && matches!(edition.scope, BriefScope::AllFeeds) {
                Some((digest.created_at, edition))
            } else {
                None
            }
        });

    let mut brief_generated_at: Option<DateTime<Utc>> = None;
    let mut stories: Vec<TopStoryCard> = Vec::new();
    let mut seen_ids: HashSet<i64> = HashSet::new();

    if let Some((created_at, edition)) = latest_global_brief {
        brief_generated_at = Some(created_at);
        let candidates = edition
            .lead_story
            .into_iter()
            .chain(edition.top_stories)
            .chain(edition.sections.into_iter().flat_map(|s| s.stories));

        let mut unread_cards = Vec::new();
        let mut read_cards = Vec::new();

        for story in candidates {
            if story.article_id <= 0 || !seen_ids.insert(story.article_id) {
                continue;
            }
            if is_brief_story_muted(&story, mute_keywords) {
                continue;
            }
            let db_article = db.get_article_by_id(story.article_id).ok().flatten();
            if let Some(article) = &db_article
                && is_article_muted(article, mute_keywords)
            {
                continue;
            }
            let is_unread = db_article.as_ref().is_none_or(|a| !a.is_read);
            let extra_sources = story.also_covered_by.len();
            let merged_count = 1 + extra_sources;
            let published_at = db_article.as_ref().map(|a| a.published_at);
            let mut texts = vec![
                story.headline.clone(),
                story.summary.clone(),
                story.category.clone(),
            ];
            if let Some(article) = &db_article {
                texts.push(article.title.clone());
                texts.push(article.summary.clone());
                texts.push(article.feed_category.clone());
            }
            let is_breaking = card_is_breaking(
                is_unread,
                published_at,
                merged_count,
                &texts,
                watchlist,
                now,
            );

            let source_name = if !story.source_name.trim().is_empty() {
                story.source_name.trim().to_string()
            } else {
                db_article
                    .as_ref()
                    .map(|a| a.feed_title.clone())
                    .unwrap_or_else(|| "Omafeeds".into())
            };

            let published_label = db_article
                .as_ref()
                .map(|article| article.relative_time())
                .filter(|label| !label.is_empty())
                .unwrap_or_else(|| story.published_label.trim().to_string());

            let card = TopStoryCard {
                article_id: story.article_id,
                source_name: truncate_clean(&source_name, 48),
                headline: truncate_clean(&story.headline, 160),
                summary: truncate_clean(&story.summary, 220),
                merged_count,
                extra_sources,
                published_label,
                is_unread,
                is_breaking,
            };
            if is_unread {
                unread_cards.push(card);
            } else {
                read_cards.push(card);
            }
        }

        for card in unread_cards.into_iter().chain(read_cards) {
            if stories.len() >= limit {
                break;
            }
            stories.push(card);
        }
    }

    // Fill any remaining slots from newest unread articles, then newest overall.
    if stories.len() < limit {
        let mut fallback = db
            .query_articles_filtered(
                &NavTarget::Unread,
                true,
                "",
                mute_keywords,
                SortOrder::NewestFirst,
                limit * 2,
            )
            .unwrap_or_default();
        if fallback.len() < limit {
            let all_recent = db
                .query_articles_filtered(
                    &NavTarget::AllArticles,
                    false,
                    "",
                    mute_keywords,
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
            let texts = vec![
                article.title.clone(),
                article.summary.clone(),
                article.feed_category.clone(),
            ];
            let is_breaking = card_is_breaking(
                is_unread,
                Some(article.published_at),
                1,
                &texts,
                watchlist,
                now,
            );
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

    let breaking_count = stories.iter().filter(|story| story.is_breaking).count();

    Ok(TopStoriesSnapshot {
        schema_version: 1,
        updated_at: now,
        brief_generated_at,
        unread_count: attention_unread,
        breaking_count,
        has_breaking: breaking_count > 0,
        display,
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
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let file_name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("bar-status.json");
    let tmp_path = path.with_file_name(format!(".{file_name}.{}.{nonce}.tmp", std::process::id()));
    fs::write(&tmp_path, body)
        .with_context(|| format!("writing temp bar status to {}", tmp_path.display()))?;
    fs::rename(&tmp_path, path)
        .with_context(|| format!("renaming bar status to {}", path.display()))?;
    Ok(())
}

/// Rebuilds the snapshot using saved `UserSettings` and persists it to the default bar status path.
pub fn refresh_bar_status_file(db: &Storage) -> Result<TopStoriesSnapshot> {
    let settings = UserSettings::load();
    refresh_bar_status_file_with_settings(db, &settings)
}

/// Rebuilds the snapshot using explicit `settings` and persists it to the default bar status path.
pub fn refresh_bar_status_file_with_settings(
    db: &Storage,
    settings: &UserSettings,
) -> Result<TopStoriesSnapshot> {
    let snapshot = build_top_stories_snapshot_with_settings(db, settings)?;
    write_snapshot_atomic(&snapshot, &default_bar_status_path())?;
    Ok(snapshot)
}

/// Checks whether the installed files in `plugin_dir` match the embedded plugin bundle.
pub fn is_plugin_up_to_date(plugin_dir: &Path) -> bool {
    PLUGIN_FILES.iter().all(|(rel, expected)| {
        fs::read_to_string(plugin_dir.join(rel))
            .map(|actual| actual == *expected)
            .unwrap_or(false)
    })
}

/// Installs the embedded Omarchy top-bar plugin files into `<plugins_dir>/mtd3v.omafeeds`
/// and removes any stale legacy `<plugins_dir>/mtd3v.omafeed` directory.
pub fn install_bar_plugin_files(plugins_dir: &Path) -> Result<PathBuf> {
    let legacy_dir = plugins_dir.join(LEGACY_PLUGIN_ID);
    if legacy_dir.exists() {
        let _ = fs::remove_dir_all(&legacy_dir);
    }

    let target_dir = plugins_dir.join(PLUGIN_ID);
    fs::create_dir_all(target_dir.join("i18n"))
        .with_context(|| format!("creating plugin directory {}", target_dir.display()))?;

    for (rel, content) in PLUGIN_FILES {
        let dest = target_dir.join(rel);
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&dest, content)
            .with_context(|| format!("writing plugin file {}", dest.display()))?;
    }

    Ok(target_dir)
}

/// Removes the Omafeeds plugin directory (and any stale legacy copy) from `plugins_dir`.
pub fn uninstall_bar_plugin_files(plugins_dir: &Path) -> Result<bool> {
    let mut removed = false;
    for id in [PLUGIN_ID, LEGACY_PLUGIN_ID] {
        let dir = plugins_dir.join(id);
        if dir.exists() {
            fs::remove_dir_all(&dir)
                .with_context(|| format!("removing plugin directory {}", dir.display()))?;
            removed = true;
        }
    }
    Ok(removed)
}

/// Queries the local filesystem status of the Omarchy plugin in `plugins_dir`.
pub fn query_bar_plugin_status_in(plugins_dir: &Path) -> BarPluginStatus {
    let install_dir = plugins_dir.join(PLUGIN_ID);
    let installed = install_dir.join("manifest.json").is_file()
        && install_dir.join("BarWidget.qml").is_file();
    let up_to_date = installed && is_plugin_up_to_date(&install_dir);
    let legacy_present = plugins_dir.join(LEGACY_PLUGIN_ID).exists();

    BarPluginStatus {
        omarchy_available: false,
        installed,
        up_to_date,
        enabled: false,
        active_on_bar: false,
        legacy_present,
        install_dir,
    }
}

fn resolve_omarchy_bin() -> PathBuf {
    let fallback = PathBuf::from("/usr/share/omarchy/bin/omarchy");
    if let Ok(path_var) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join("omarchy");
            if candidate.is_file() {
                return candidate;
            }
        }
    }
    if fallback.is_file() {
        return fallback;
    }
    PathBuf::from("omarchy")
}

fn omarchy_shell_json_path() -> PathBuf {
    if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME")
        && !xdg.trim().is_empty()
    {
        return PathBuf::from(xdg).join("omarchy").join("shell.json");
    }
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("omarchy")
        .join("shell.json")
}

/// Returns `true` if `plugin_id` is placed in any section of `shell.json`'s `bar.layout`.
pub fn is_plugin_in_shell_layout(shell_json: &str, plugin_id: &str) -> bool {
    let Ok(val) = serde_json::from_str::<serde_json::Value>(shell_json) else {
        return false;
    };
    let Some(layout) = val
        .get("bar")
        .and_then(|b| b.get("layout"))
        .and_then(|l| l.as_object())
    else {
        return false;
    };
    layout.values().any(|section| {
        section.as_array().is_some_and(|items| {
            items
                .iter()
                .any(|item| item.get("id").and_then(|id| id.as_str()) == Some(plugin_id))
        })
    })
}

/// Queries filesystem state, `omarchy plugin list --json`, and `~/.config/omarchy/shell.json`.
pub fn query_bar_plugin_status() -> BarPluginStatus {
    let mut status = query_bar_plugin_status_in(&omarchy_plugins_dir());
    let omarchy_bin = resolve_omarchy_bin();

    if let Ok(output) = Command::new(&omarchy_bin)
        .args(["plugin", "list", "--json"])
        .output()
    {
        status.omarchy_available = true;
        if output.status.success()
            && let Ok(list) = serde_json::from_slice::<Vec<serde_json::Value>>(&output.stdout)
            && let Some(entry) = list
                .iter()
                .find(|v| v.get("id").and_then(|s| s.as_str()) == Some(PLUGIN_ID))
        {
            status.enabled = entry
                .get("enabled")
                .and_then(|b| b.as_bool())
                .unwrap_or(false);
            status.active_on_bar = entry
                .get("active")
                .and_then(|b| b.as_bool())
                .unwrap_or(false);
        }
    }

    if let Ok(shell_raw) = fs::read_to_string(omarchy_shell_json_path())
        && is_plugin_in_shell_layout(&shell_raw, PLUGIN_ID)
    {
        status.active_on_bar = status.enabled;
    }

    status
}

/// Installs (or updates) the Omarchy top-bar plugin, validates it, and optionally places it on the bar.
pub fn install_bar_plugin(add_to_bar: bool) -> Result<BarPluginStatus> {
    let target_dir = install_bar_plugin_files(&omarchy_plugins_dir())?;
    let omarchy_bin = resolve_omarchy_bin();

    let validate = Command::new(&omarchy_bin)
        .arg("plugin")
        .arg("validate")
        .arg(&target_dir)
        .output();
    if let Ok(out) = validate
        && !out.status.success()
    {
        let stderr = String::from_utf8_lossy(&out.stderr);
        anyhow::bail!("omarchy plugin validate failed: {}", stderr.trim());
    }

    if add_to_bar {
        let enable = Command::new(&omarchy_bin)
            .args(["plugin", "enable", PLUGIN_ID])
            .output()
            .context("running omarchy plugin enable")?;
        if !enable.status.success() {
            let err = String::from_utf8_lossy(&enable.stderr);
            anyhow::bail!("omarchy plugin enable failed: {}", err.trim());
        }

        let put = Command::new(&omarchy_bin)
            .args(["bar", "put", PLUGIN_ID, "--section", "right"])
            .output()
            .context("running omarchy bar put")?;
        if !put.status.success() {
            let err = String::from_utf8_lossy(&put.stderr);
            anyhow::bail!("omarchy bar put failed: {}", err.trim());
        }
    }

    Ok(query_bar_plugin_status())
}

/// Disables and uninstalls the Omarchy top-bar plugin.
pub fn uninstall_bar_plugin() -> Result<BarPluginStatus> {
    let omarchy_bin = resolve_omarchy_bin();
    let _ = Command::new(&omarchy_bin)
        .args(["plugin", "disable", PLUGIN_ID])
        .output();
    uninstall_bar_plugin_files(&omarchy_plugins_dir())?;
    Ok(query_bar_plugin_status())
}
