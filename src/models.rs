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
    Discover,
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
            Self::Discover => "Discover & Catalog".into(),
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

    pub fn reading_time_minutes(&self) -> usize {
        let words = self.content_text.split_whitespace().count();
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
        && pos > max_chars / 2
    {
        out.truncate(pos);
    }
    out.push('…');
    out
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ContentBlock {
    Heading { level: u8, text: String },
    Paragraph(String),
    Quote(String),
    Code(String),
    ListItem(String),
    Image { url: String, alt: String },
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
}

#[derive(Debug, Clone, Default)]
pub struct SmartCounts {
    pub all: usize,
    pub unread: usize,
    pub starred: usize,
    pub read_later: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DigestRecord {
    pub id: i64,
    pub title: String,
    pub content: String,
    pub agent_name: String,
    pub created_at: DateTime<Utc>,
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
