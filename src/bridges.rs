use std::collections::{HashMap, HashSet};

use anyhow::{Context, Result, anyhow};
use chrono::{DateTime, Utc};
use serde::Deserialize;

use crate::agent::run_agent_prompt_with_schema;
use crate::config::UserSettings;
use crate::models::{Article, BriefWindow};
use crate::signals::is_article_muted;

const MAX_BRIDGE_CANDIDATES: usize = 16;
const MAX_PER_CATEGORY: usize = 2;
const MAX_CATEGORIES: usize = 8;
const MIN_BRIDGE_ARTICLES: usize = 4;
const MAX_BRIDGES: usize = 5;
const MAX_TENSIONS: usize = 3;

/// How many recent articles to read before the cross-feed candidate picker runs.
pub const BRIDGE_QUERY_LIMIT: usize = 40;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgeRelationship {
    TechnicalContext,
    PolicyImpact,
    SecondOrderEffect,
}

impl BridgeRelationship {
    pub fn label(self) -> &'static str {
        match self {
            Self::TechnicalContext => "Technical Context",
            Self::PolicyImpact => "Policy Impact",
            Self::SecondOrderEffect => "Second-Order Effect",
        }
    }

    pub fn as_db_str(self) -> &'static str {
        match self {
            Self::TechnicalContext => "technical_context",
            Self::PolicyImpact => "policy_impact",
            Self::SecondOrderEffect => "second_order_effect",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "technical_context" | "technical context" => Some(Self::TechnicalContext),
            "policy_impact" | "policy impact" => Some(Self::PolicyImpact),
            "second_order_effect" | "second-order effect" | "second order effect" => {
                Some(Self::SecondOrderEffect)
            }
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeArticleRef {
    pub article_id: i64,
    pub headline: String,
    pub source_name: String,
    pub category: String,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoryBridge {
    pub articles: Vec<BridgeArticleRef>,
    pub relationship: BridgeRelationship,
    pub insight: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoryTension {
    pub topic: String,
    pub thesis_article_id: i64,
    pub thesis_headline: String,
    pub thesis_source: String,
    pub thesis: String,
    pub counter_article_id: i64,
    pub counter_headline: String,
    pub counter_source: String,
    pub counter_argument: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrossFeedSense {
    pub cache_key: String,
    pub bridges: Vec<StoryBridge>,
    pub tensions: Vec<StoryTension>,
    pub agent_name: String,
    pub generated_at: DateTime<Utc>,
}

/// Order-independent cache key for a candidate set inside one brief window.
pub fn bridges_cache_key(window: BriefWindow, articles: &[Article]) -> String {
    let mut ids: Vec<i64> = articles.iter().map(|article| article.id).collect();
    ids.sort_unstable();
    ids.dedup();
    let joined = ids.iter().map(i64::to_string).collect::<Vec<_>>().join(",");
    format!("bridges:{}:{joined}", window.as_db_str())
}

fn category_label(article: &Article) -> String {
    let trimmed = article.feed_category.trim();
    if trimmed.is_empty() {
        "General".to_string()
    } else {
        trimmed.to_string()
    }
}

fn same_feed(left: &Article, right: &Article) -> bool {
    if left.feed_id > 0 && right.feed_id > 0 {
        return left.feed_id == right.feed_id;
    }
    left.feed_title
        .trim()
        .eq_ignore_ascii_case(right.feed_title.trim())
}

/// Picks a diverse, newest-first sample across categories for one synthesis pass.
///
/// Input order is preserved as the recency order (`published_at DESC`). At most two
/// articles are taken from each category, and at most eight categories are considered.
pub fn select_bridge_candidates(
    articles: &[Article],
    mute_keywords: &[String],
) -> Result<Vec<Article>> {
    let mut groups: Vec<(String, Vec<Article>)> = Vec::new();
    let mut seen_ids = HashSet::new();

    for article in articles {
        if is_article_muted(article, mute_keywords) || !seen_ids.insert(article.id) {
            continue;
        }
        let category = category_label(article);
        if let Some((_, bucket)) = groups.iter_mut().find(|(name, _)| name == &category) {
            bucket.push(article.clone());
        } else if groups.len() < MAX_CATEGORIES {
            groups.push((category, vec![article.clone()]));
        }
    }

    if groups.len() < 2 {
        return Err(anyhow!(
            "Need articles from at least two categories to find cross-feed connections."
        ));
    }

    let mut picked = Vec::new();
    for round in 0..MAX_PER_CATEGORY {
        for (_, bucket) in &groups {
            if picked.len() >= MAX_BRIDGE_CANDIDATES {
                break;
            }
            if let Some(article) = bucket.get(round) {
                picked.push(article.clone());
            }
        }
    }

    if picked.len() < MIN_BRIDGE_ARTICLES {
        return Err(anyhow!(
            "Need at least 4 articles across categories to find cross-feed connections."
        ));
    }

    Ok(picked)
}

const CROSS_FEED_JSON_SCHEMA: &str = r#"{"type":"object","properties":{"bridges":{"type":"array","items":{"type":"object","properties":{"article_ids":{"type":"array","items":{"type":"integer"}},"relationship":{"type":"string","enum":["technical_context","policy_impact","second_order_effect"]},"insight":{"type":"string"}},"required":["article_ids","relationship","insight"],"additionalProperties":false}},"tensions":{"type":"array","items":{"type":"object","properties":{"topic":{"type":"string"},"thesis_article_id":{"type":"integer"},"thesis":{"type":"string"},"counter_article_id":{"type":"integer"},"counter_argument":{"type":"string"}},"required":["topic","thesis_article_id","thesis","counter_article_id","counter_argument"],"additionalProperties":false}}},"required":["bridges","tensions"],"additionalProperties":false}"#;

#[derive(Debug, Deserialize)]
struct RawCrossFeedSense {
    #[serde(default)]
    bridges: Vec<RawBridge>,
    #[serde(default)]
    tensions: Vec<RawTension>,
}

#[derive(Debug, Deserialize)]
struct RawBridge {
    #[serde(default)]
    article_ids: Vec<i64>,
    #[serde(default)]
    relationship: String,
    #[serde(default)]
    insight: String,
}

#[derive(Debug, Deserialize)]
struct RawTension {
    #[serde(default)]
    topic: String,
    #[serde(default)]
    thesis_article_id: i64,
    #[serde(default)]
    thesis: String,
    #[serde(default)]
    counter_article_id: i64,
    #[serde(default)]
    counter_argument: String,
}

fn build_cross_feed_prompt(articles: &[Article]) -> String {
    let mut items = String::new();
    for article in articles {
        items.push_str(&format!(
            "[id={}] [{} | {} | {}] {}\n{}\n\n",
            article.id,
            category_label(article),
            article.feed_title,
            article.relative_time(),
            article.title,
            article.excerpt(600),
        ));
    }

    format!(
        "You are a sense-making editor connecting stories across different beats of a newspaper.\n\
Do NOT run shell commands, curl, or other tools.\n\
The articles below are recent items from different categories. Find non-obvious links and genuine disagreements.\n\
Stay strictly grounded in the provided text. Do not invent facts, quotes, or article ids.\n\
Every article id you return MUST appear verbatim in the [id=...] list.\n\n\
Return ONLY a JSON object with:\n\
- `bridges`: 3 to 5 objects. Each links 2 to 4 articles from DIFFERENT categories. \
`relationship` is exactly one of `technical_context`, `policy_impact`, `second_order_effect`. \
`insight` is ONE crisp sentence explaining why these specific pieces connect. \
Skip obvious restatements of the same story.\n\
- `tensions`: 1 to 3 objects. Each is a real disagreement across different feeds. \
`topic` is a short label. `thesis` and `counter_argument` are one sentence each, grounded in that article. \
`thesis_article_id` and `counter_article_id` must be different articles from different feeds.\n\n\
Articles:\n{items}"
    )
}

fn article_ref(article: &Article) -> BridgeArticleRef {
    BridgeArticleRef {
        article_id: article.id,
        headline: article.title.clone(),
        source_name: article.feed_title.clone(),
        category: category_label(article),
        url: article.url.clone(),
    }
}

/// Parses a structured cross-feed response, including a Grok `--json-schema` envelope,
/// direct JSON, or markdown-fenced JSON. Unknown ids, same-category bridges, and
/// same-feed tensions are dropped.
pub fn parse_cross_feed_sense(
    raw: &str,
    window: BriefWindow,
    articles: &[Article],
    agent_name: &str,
) -> Result<CrossFeedSense> {
    let parsed = extract_raw_cross_feed_sense(raw)?;
    let by_id: HashMap<i64, &Article> = articles
        .iter()
        .map(|article| (article.id, article))
        .collect();

    let mut bridges = Vec::new();
    for bridge in parsed.bridges {
        if bridges.len() >= MAX_BRIDGES {
            break;
        }
        let Some(relationship) = BridgeRelationship::parse(&bridge.relationship) else {
            continue;
        };
        let insight = bridge.insight.trim();
        if insight.is_empty() {
            continue;
        }

        let mut refs = Vec::new();
        let mut seen = HashSet::new();
        let mut categories = HashSet::new();
        for article_id in bridge.article_ids {
            if !seen.insert(article_id) {
                continue;
            }
            let Some(article) = by_id.get(&article_id).copied() else {
                continue;
            };
            categories.insert(category_label(article));
            refs.push(article_ref(article));
        }
        if !(2..=4).contains(&refs.len()) || categories.len() < 2 {
            continue;
        }
        bridges.push(StoryBridge {
            articles: refs,
            relationship,
            insight: insight.to_string(),
        });
    }

    let mut tensions = Vec::new();
    for tension in parsed.tensions {
        if tensions.len() >= MAX_TENSIONS {
            break;
        }
        if tension.thesis_article_id == tension.counter_article_id {
            continue;
        }
        let thesis_text = tension.thesis.trim();
        let counter_text = tension.counter_argument.trim();
        if thesis_text.is_empty() || counter_text.is_empty() {
            continue;
        }
        let Some(thesis_article) = by_id.get(&tension.thesis_article_id).copied() else {
            continue;
        };
        let Some(counter_article) = by_id.get(&tension.counter_article_id).copied() else {
            continue;
        };
        if same_feed(thesis_article, counter_article) {
            continue;
        }
        let topic = tension.topic.trim();
        tensions.push(StoryTension {
            topic: if topic.is_empty() {
                "Two angles".to_string()
            } else {
                topic.to_string()
            },
            thesis_article_id: thesis_article.id,
            thesis_headline: thesis_article.title.clone(),
            thesis_source: thesis_article.feed_title.clone(),
            thesis: thesis_text.to_string(),
            counter_article_id: counter_article.id,
            counter_headline: counter_article.title.clone(),
            counter_source: counter_article.feed_title.clone(),
            counter_argument: counter_text.to_string(),
        });
    }

    if bridges.is_empty() && tensions.is_empty() {
        return Err(anyhow!(
            "Cross-feed response did not contain any bridges or tensions"
        ));
    }

    Ok(CrossFeedSense {
        cache_key: bridges_cache_key(window, articles),
        bridges,
        tensions,
        agent_name: agent_name.to_string(),
        generated_at: Utc::now(),
    })
}

/// Asks the active agent for cross-feed bridges and tensions over `articles`.
///
/// `articles` must already be the diverse candidate set. Grok receives the strict
/// JSON schema; every agent response is parsed by [`parse_cross_feed_sense`].
pub fn run_cross_feed_synthesis(
    settings: &UserSettings,
    window: BriefWindow,
    articles: &[Article],
) -> Result<(String, CrossFeedSense)> {
    let categories: HashSet<String> = articles.iter().map(category_label).collect();
    if categories.len() < 2 {
        return Err(anyhow!(
            "Need articles from at least two categories to find cross-feed connections."
        ));
    }
    if articles.len() < MIN_BRIDGE_ARTICLES {
        return Err(anyhow!(
            "Need at least 4 articles across categories to find cross-feed connections."
        ));
    }

    let prompt = build_cross_feed_prompt(articles);
    let (agent_id, raw) =
        run_agent_prompt_with_schema(settings, &prompt, Some(CROSS_FEED_JSON_SCHEMA))?;
    let sense = parse_cross_feed_sense(&raw, window, articles, &agent_id)?;
    Ok((agent_id, sense))
}

fn extract_raw_cross_feed_sense(raw: &str) -> Result<RawCrossFeedSense> {
    let trimmed = raw.trim();
    if let Ok(value) = serde_json::from_str::<serde_json::Value>(trimmed)
        && let Some(sense) = extract_sense_from_value(&value)?
    {
        return Ok(sense);
    }

    if let Some(obj_slice) = extract_json_object(trimmed)
        && let Ok(value) = serde_json::from_str::<serde_json::Value>(obj_slice)
        && let Some(sense) = extract_sense_from_value(&value)?
    {
        return Ok(sense);
    }

    Err(anyhow!(
        "Agent response did not contain a valid structured cross-feed JSON object"
    ))
}

fn extract_sense_from_value(value: &serde_json::Value) -> Result<Option<RawCrossFeedSense>> {
    match value {
        serde_json::Value::Object(map) => {
            if map.get("is_error").and_then(|flag| flag.as_bool()) == Some(true) {
                let msg = map
                    .get("result")
                    .or_else(|| map.get("text"))
                    .or_else(|| map.get("error"))
                    .and_then(|item| item.as_str())
                    .unwrap_or("unknown agent error");
                return Err(anyhow!("Agent returned an error: {msg}"));
            }
            if map.contains_key("bridges") || map.contains_key("tensions") {
                let sense: RawCrossFeedSense =
                    serde_json::from_value(value.clone()).context("parsing cross-feed JSON")?;
                return Ok(Some(sense));
            }
            for key in ["structured_output", "structuredOutput", "result", "text"] {
                if let Some(inner) = map.get(key)
                    && !inner.is_null()
                    && let Some(sense) = extract_sense_from_value(inner)?
                {
                    return Ok(Some(sense));
                }
            }
            Ok(None)
        }
        serde_json::Value::String(text) => {
            if text.trim().is_empty() {
                return Ok(None);
            }
            match extract_raw_cross_feed_sense(text) {
                Ok(sense) => Ok(Some(sense)),
                Err(_) => Ok(None),
            }
        }
        _ => Ok(None),
    }
}

fn extract_json_object(raw: &str) -> Option<&str> {
    let trimmed = raw.trim();
    if trimmed.starts_with('{') && trimmed.ends_with('}') {
        return Some(trimmed);
    }
    let start = raw.find('{')?;
    let end = raw.rfind('}')?;
    if end > start {
        Some(&raw[start..=end])
    } else {
        None
    }
}
