use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum PresentationMode {
    TitleOnly,
    #[default]
    Magazine,
    Cards,
    Post,
}

impl PresentationMode {
    pub fn label(&self) -> &'static str {
        match self {
            Self::TitleOnly => "Title List",
            Self::Magazine => "Magazine",
            Self::Cards => "Cards",
            Self::Post => "Full Post",
        }
    }

    pub fn short_label(&self) -> &'static str {
        match self {
            Self::TitleOnly => "List",
            Self::Magazine => "Magazine",
            Self::Cards => "Cards",
            Self::Post => "Post",
        }
    }

    pub fn all() -> [Self; 4] {
        [Self::TitleOnly, Self::Magazine, Self::Cards, Self::Post]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SortOrder {
    #[default]
    NewestFirst,
    OldestFirst,
}

impl SortOrder {
    pub fn label(&self) -> &'static str {
        match self {
            Self::NewestFirst => "Newest",
            Self::OldestFirst => "Oldest",
        }
    }

    pub fn toggle(&self) -> Self {
        match self {
            Self::NewestFirst => Self::OldestFirst,
            Self::OldestFirst => Self::NewestFirst,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum NavTarget {
    #[default]
    AllArticles,
    Unread,
    Starred,
    ReadLater,
    AiBriefing,
    Storylines,
    Discover,
    Research,
    Category(String),
    Feed(i64),
}

impl NavTarget {
    pub fn title(&self, feeds: &[Feed]) -> String {
        match self {
            Self::AllArticles => "All Articles".into(),
            Self::Unread => "Unread".into(),
            Self::Starred => "Starred".into(),
            Self::ReadLater => "Read Later".into(),
            Self::AiBriefing => "AI Daily Briefing".into(),
            Self::Storylines => "Living Storylines".into(),
            Self::Discover => "Discover & Catalog".into(),
            Self::Research => "Research".into(),
            Self::Category(cat) => cat.clone(),
            Self::Feed(id) => feeds
                .iter()
                .find(|f| f.id == *id)
                .map(|f| f.title.clone())
                .unwrap_or_else(|| "Feed".into()),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Feed {
    pub id: i64,
    pub title: String,
    pub url: String,
    pub site_url: String,
    pub category: String,
    pub description: String,
    pub icon_url: Option<String>,
    /// Transparent PNG suitable for the reading header. Opaque logos stay out of this field.
    #[serde(default)]
    pub logo_url: Option<String>,
    pub last_fetched_at: Option<DateTime<Utc>>,
    pub last_error: Option<String>,
    pub unread_count: usize,
    pub total_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Article {
    pub id: i64,
    pub feed_id: i64,
    pub feed_title: String,
    pub feed_category: String,
    pub guid: String,
    pub title: String,
    pub url: String,
    pub author: Option<String>,
    pub summary: String,
    pub content_html: String,
    pub content_text: String,
    pub image_url: Option<String>,
    pub published_at: DateTime<Utc>,
    pub is_read: bool,
    pub is_starred: bool,
    pub is_read_later: bool,
    pub ai_summary: Option<String>,
    pub ai_takeaways: Option<String>,
    #[serde(default)]
    pub full_content_html: Option<String>,
    #[serde(default)]
    pub full_content_text: Option<String>,
    #[serde(default)]
    pub full_image_url: Option<String>,
    #[serde(default)]
    pub full_fetched_at: Option<DateTime<Utc>>,
}

impl Article {
    pub fn relative_time(&self) -> String {
        let now = Utc::now();
        let diff = now.signed_duration_since(self.published_at);
        if diff.num_seconds() < 60 {
            "just now".into()
        } else if diff.num_minutes() < 60 {
            format!("{}m ago", diff.num_minutes())
        } else if diff.num_hours() < 24 {
            format!("{}h ago", diff.num_hours())
        } else if diff.num_days() < 7 {
            format!("{}d ago", diff.num_days())
        } else {
            self.published_at.format("%b %d, %Y").to_string()
        }
    }

    pub fn has_full_content(&self) -> bool {
        self.full_content_text
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty())
    }

    pub fn effective_content_html(&self) -> &str {
        self.full_content_html
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&self.content_html)
    }

    pub fn effective_content_text(&self) -> &str {
        self.full_content_text
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&self.content_text)
    }

    pub fn effective_image_url(&self) -> Option<&str> {
        self.full_image_url
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .or(self.image_url.as_deref())
    }

    pub fn reading_time_minutes(&self) -> usize {
        let words = self.effective_content_text().split_whitespace().count();
        (words / 220).max(1)
    }

    pub fn excerpt(&self, max_chars: usize) -> String {
        let source = if !self.summary.trim().is_empty() {
            self.summary.trim()
        } else {
            self.content_text.trim()
        };
        truncate_clean(source, max_chars)
    }
}

pub fn truncate_clean(s: &str, max_chars: usize) -> String {
    let normalized: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if normalized.chars().count() <= max_chars {
        return normalized;
    }
    let mut out = String::new();
    for (i, ch) in normalized.chars().enumerate() {
        if i + 1 >= max_chars {
            break;
        }
        out.push(ch);
    }
    if let Some(pos) = out.rfind(' ')
        && out[..pos].chars().count() > max_chars / 2
    {
        out.truncate(pos);
    }
    out.push('…');
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VideoProvider {
    YouTube,
    Vimeo,
    PeerTube,
    Direct,
}

impl VideoProvider {
    pub fn label(&self) -> &'static str {
        match self {
            Self::YouTube => "YouTube",
            Self::Vimeo => "Vimeo",
            Self::PeerTube => "PeerTube",
            Self::Direct => "Video",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ContentBlock {
    Heading { level: u8, text: String },
    Paragraph(String),
    Quote(String),
    Code(String),
    ListItem(String),
    Image { url: String, alt: String },
    Video {
        url: String,
        thumbnail_url: Option<String>,
        title: Option<String>,
        provider: VideoProvider,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum CatalogSourceKind {
    #[default]
    Publication,
    YouTube,
    Newsletter,
    Community,
    Podcast,
}

impl CatalogSourceKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Publication => "publication",
            Self::YouTube => "youtube",
            Self::Newsletter => "newsletter",
            Self::Community => "community",
            Self::Podcast => "podcast",
        }
    }

    pub fn from_str_lossy(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "youtube" | "video" | "creator" => Self::YouTube,
            "newsletter" | "blog" | "substack" => Self::Newsletter,
            "community" | "forum" | "aggregator" => Self::Community,
            "podcast" | "audio" => Self::Podcast,
            _ => Self::Publication,
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::Publication => "Publication",
            Self::YouTube => "YouTube",
            Self::Newsletter => "Newsletter & Blog",
            Self::Community => "Community",
            Self::Podcast => "Podcast",
        }
    }

    pub fn badge(&self) -> &'static str {
        match self {
            Self::Publication => "News & Mag",
            Self::YouTube => "▶ YouTube",
            Self::Newsletter => "✉ Newsletter",
            Self::Community => "⚡ Community",
            Self::Podcast => "🎙 Podcast",
        }
    }

    pub fn infer_from_url(url: &str, tags: &[String]) -> Self {
        let lower = url.to_ascii_lowercase();
        if lower.contains("youtube.com/feeds/videos.xml") || lower.contains("youtu.be") {
            return Self::YouTube;
        }
        if lower.contains("substack.com")
            || lower.contains("beehiiv.com")
            || lower.contains("buttondown.")
            || lower.contains("ghost.io")
            || tags
                .iter()
                .any(|t| matches!(t.as_str(), "newsletter" | "weekly" | "essays"))
        {
            return Self::Newsletter;
        }
        if lower.contains("news.ycombinator.com")
            || lower.contains("hnrss.org")
            || lower.contains("lobste.rs")
            || lower.contains("reddit.com")
            || lower.contains("elektronauts.com")
            || lower.contains("slashdot.org")
            || tags
                .iter()
                .any(|t| matches!(t.as_str(), "community" | "forum" | "hn"))
        {
            return Self::Community;
        }
        if lower.contains("podcast")
            || tags.iter().any(|t| t == "podcast" || t == "audio")
        {
            return Self::Podcast;
        }
        Self::Publication
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CatalogEntry {
    pub id: i64,
    pub title: String,
    pub url: String,
    pub site_url: String,
    pub category: String,
    pub description: String,
    pub tags: Vec<String>,
    pub source: String,
    pub verified: bool,
    #[serde(default)]
    pub source_kind: CatalogSourceKind,
    #[serde(default)]
    pub featured: bool,
    #[serde(default)]
    pub popularity: u8,
}

#[derive(Debug, Clone, Default)]
pub struct SmartCounts {
    pub all: usize,
    pub unread: usize,
    pub starred: usize,
    pub read_later: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum BriefWindow {
    #[default]
    Today,
    CatchUp48h,
    ThisWeek,
}

impl BriefWindow {
    pub fn all() -> [Self; 3] {
        [Self::Today, Self::CatchUp48h, Self::ThisWeek]
    }

    pub fn hours(&self) -> i64 {
        match self {
            Self::Today => 24,
            Self::CatchUp48h => 48,
            Self::ThisWeek => 168,
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::Today => "Today",
            Self::CatchUp48h => "48h Catch-Up",
            Self::ThisWeek => "This Week",
        }
    }

    pub fn short_label(&self) -> &'static str {
        match self {
            Self::Today => "Today",
            Self::CatchUp48h => "48h",
            Self::ThisWeek => "7d",
        }
    }

    pub fn prompt_label(&self) -> &'static str {
        match self {
            Self::Today => "the past 24 hours (Today)",
            Self::CatchUp48h => "the past 48 hours (48h Catch-Up)",
            Self::ThisWeek => "the past 7 days (This Week)",
        }
    }

    pub fn sample_limit(&self) -> usize {
        match self {
            Self::Today => 50,
            Self::CatchUp48h => 60,
            Self::ThisWeek => 75,
        }
    }

    pub fn cutoff(&self, now: DateTime<Utc>) -> DateTime<Utc> {
        now - chrono::Duration::hours(self.hours())
    }

    pub fn as_db_str(&self) -> &'static str {
        match self {
            Self::Today => "today",
            Self::CatchUp48h => "48h",
            Self::ThisWeek => "7d",
        }
    }

    pub fn from_db_str(s: &str) -> Self {
        match s {
            "48h" | "catch_up_48h" => Self::CatchUp48h,
            "7d" | "this_week" => Self::ThisWeek,
            _ => Self::Today,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum BriefScope {
    #[default]
    AllFeeds,
    Category(String),
}

impl BriefScope {
    pub fn label(&self) -> String {
        match self {
            Self::AllFeeds => "All Feeds".into(),
            Self::Category(cat) => cat.clone(),
        }
    }

    pub fn category_name(&self) -> Option<&str> {
        match self {
            Self::AllFeeds => None,
            Self::Category(cat) => Some(cat.as_str()),
        }
    }

    pub fn masthead(&self, window: BriefWindow) -> String {
        match self {
            Self::AllFeeds => match window {
                BriefWindow::Today => "OMAFEEDS DAILY".into(),
                BriefWindow::CatchUp48h => "OMAFEEDS · 48H CATCH-UP".into(),
                BriefWindow::ThisWeek => "OMAFEEDS WEEKLY".into(),
            },
            Self::Category(cat) => match window {
                BriefWindow::Today => format!("{} · DAILY BRIEF", cat.to_uppercase()),
                BriefWindow::CatchUp48h => format!("{} · 48H CATCH-UP", cat.to_uppercase()),
                BriefWindow::ThisWeek => format!("{} · WEEKLY BRIEF", cat.to_uppercase()),
            },
        }
    }

    pub fn as_db_str(&self) -> String {
        match self {
            Self::AllFeeds => "all".into(),
            Self::Category(cat) => format!("category:{cat}"),
        }
    }

    pub fn from_db_str(s: &str) -> Self {
        if let Some(cat) = s.strip_prefix("category:")
            && !cat.trim().is_empty()
        {
            Self::Category(cat.to_string())
        } else {
            Self::AllFeeds
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DigestRecord {
    pub id: i64,
    pub title: String,
    pub content: String,
    pub agent_name: String,
    pub created_at: DateTime<Utc>,
    #[serde(default)]
    pub scope: BriefScope,
    #[serde(default)]
    pub window: BriefWindow,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DailyBriefEdition {
    pub masthead: String,
    pub edition_summary: String,
    pub lead_story: Option<BriefStory>,
    #[serde(default)]
    pub top_stories: Vec<BriefStory>,
    #[serde(default)]
    pub sections: Vec<BriefSection>,
    #[serde(default)]
    pub deep_reads: Vec<BriefStory>,
    #[serde(default)]
    pub duplicates_filtered: usize,
    #[serde(default)]
    pub total_articles_considered: usize,
    #[serde(default)]
    pub scope: BriefScope,
    #[serde(default)]
    pub window: BriefWindow,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct BriefSection {
    pub title: String,
    #[serde(default)]
    pub stories: Vec<BriefStory>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct BriefStory {
    pub article_id: i64,
    pub headline: String,
    pub summary: String,
    #[serde(default)]
    pub why_it_matters: String,
    #[serde(default)]
    pub source_name: String,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub image_url: Option<String>,
    #[serde(default)]
    pub published_label: String,
    #[serde(default)]
    pub also_covered_by: Vec<BriefCoverage>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct BriefCoverage {
    pub article_id: i64,
    pub source_name: String,
    pub title: String,
    #[serde(default)]
    pub url: String,
}

impl BriefStory {
    pub fn source_count(&self) -> usize {
        self.cluster_article_ids().len()
    }

    /// Returns unique article IDs in this story cluster, primary first.
    pub fn cluster_article_ids(&self) -> Vec<i64> {
        let mut ids = Vec::with_capacity(1 + self.also_covered_by.len());
        ids.push(self.article_id);
        for cov in &self.also_covered_by {
            if !ids.contains(&cov.article_id) {
                ids.push(cov.article_id);
            }
        }
        ids
    }

    /// Order-independent cache key derived from the sorted unique article IDs in this cluster.
    pub fn coverage_cache_key(&self) -> String {
        let mut ids = self.cluster_article_ids();
        ids.sort_unstable();
        ids.iter()
            .map(i64::to_string)
            .collect::<Vec<_>>()
            .join(",")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CoverageComparison {
    pub story_headline: String,
    #[serde(default)]
    pub consensus: Vec<String>,
    #[serde(default)]
    pub unique_details: Vec<SourceUniqueDetails>,
    #[serde(default)]
    pub framing_differences: Vec<FramingDifference>,
    #[serde(default)]
    pub sources: Vec<BriefCoverage>,
    #[serde(default)]
    pub agent_name: String,
    pub generated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SourceUniqueDetails {
    pub source_name: String,
    #[serde(default)]
    pub article_id: Option<i64>,
    #[serde(default)]
    pub details: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FramingDifference {
    pub aspect: String,
    pub comparison: String,
    #[serde(default)]
    pub source_angles: Vec<SourceAngle>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SourceAngle {
    pub source_name: String,
    pub angle: String,
}

impl DailyBriefEdition {
    /// Parses a stored digest's `content` as a structured `DailyBriefEdition`,
    /// returning `None` for legacy plain-text digests.
    pub fn from_digest_content(content: &str) -> Option<Self> {
        let trimmed = content.trim();
        if !trimmed.starts_with('{') {
            return None;
        }
        serde_json::from_str(trimmed).ok()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentInfo {
    pub id: String,
    pub name: String,
    pub binary: String,
    pub available: bool,
    pub is_omarchy_default: bool,
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AiActionKind {
    Summarize,
    KeyTakeaways,
    ExplainAndCritique,
    Ask(String),
}

impl AiActionKind {
    pub fn label(&self) -> String {
        match self {
            Self::Summarize => "Summary".into(),
            Self::KeyTakeaways => "Key Takeaways".into(),
            Self::ExplainAndCritique => "Deep Analysis".into(),
            Self::Ask(q) => format!("Q: {}", truncate_clean(q, 48)),
        }
    }
}

// --- Feed Health & Noise Doctor ---

pub const NOISY_POSTS_PER_WEEK_THRESHOLD: f32 = 20.0;
pub const NOISY_MODERATE_POSTS_PER_WEEK: f32 = 10.0;
pub const NOISY_MODERATE_UNREAD_THRESHOLD: usize = 20;
pub const NOISY_MODERATE_READ_RATIO: f32 = 0.25;
pub const NOISY_BACKLOG_UNREAD_THRESHOLD: usize = 50;
pub const NOISY_BACKLOG_READ_RATIO: f32 = 0.15;
pub const DORMANT_DAYS_THRESHOLD: i64 = 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FeedHealthStatus {
    Failing,
    Noisy,
    Dormant,
    Healthy,
}

impl FeedHealthStatus {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Failing => "Failing",
            Self::Noisy => "Noisy",
            Self::Dormant => "Dormant",
            Self::Healthy => "Healthy",
        }
    }

    pub fn sort_priority(&self) -> u8 {
        match self {
            Self::Failing => 0,
            Self::Noisy => 1,
            Self::Dormant => 2,
            Self::Healthy => 3,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FeedHealthReport {
    pub feed_id: i64,
    pub title: String,
    pub url: String,
    pub site_url: String,
    pub category: String,
    pub last_fetched_at: Option<DateTime<Utc>>,
    pub last_error: Option<String>,
    pub consecutive_failures: u32,
    pub total_articles: usize,
    pub read_articles: usize,
    pub unread_articles: usize,
    pub read_ratio: f32,
    pub recent_articles_30d: usize,
    pub posts_per_week: f32,
    pub last_published_at: Option<DateTime<Utc>>,
    pub status: FeedHealthStatus,
}

/// Classifies a feed's health status deterministically for a given reference timestamp `now`.
#[allow(clippy::too_many_arguments)]
pub fn classify_feed_health(
    last_fetched_at: Option<DateTime<Utc>>,
    last_error: Option<&str>,
    consecutive_failures: u32,
    total_articles: usize,
    unread_articles: usize,
    read_ratio: f32,
    posts_per_week: f32,
    last_published_at: Option<DateTime<Utc>>,
    now: DateTime<Utc>,
) -> FeedHealthStatus {
    if consecutive_failures > 0 || last_error.is_some_and(|e| !e.trim().is_empty()) {
        return FeedHealthStatus::Failing;
    }

    if last_fetched_at.is_some() {
        let is_stale = match last_published_at {
            None => total_articles == 0,
            Some(ts) => now.signed_duration_since(ts).num_days() > DORMANT_DAYS_THRESHOLD,
        };
        if is_stale {
            return FeedHealthStatus::Dormant;
        }
    }

    let is_noisy = posts_per_week >= NOISY_POSTS_PER_WEEK_THRESHOLD
        || (posts_per_week >= NOISY_MODERATE_POSTS_PER_WEEK
            && unread_articles >= NOISY_MODERATE_UNREAD_THRESHOLD
            && read_ratio < NOISY_MODERATE_READ_RATIO)
        || (unread_articles >= NOISY_BACKLOG_UNREAD_THRESHOLD
            && read_ratio < NOISY_BACKLOG_READ_RATIO);
    if is_noisy {
        return FeedHealthStatus::Noisy;
    }

    FeedHealthStatus::Healthy
}
