use anyhow::{Context, Result, anyhow};
use chrono::Utc;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::agent::extract_structured_json_object;
use crate::catalog::youtube_shorts_free_url;
use crate::models::{Article, CatalogEntry};
use crate::storage::Storage;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClaimStatus {
    Corroborated,
    #[default]
    SingleSource,
    Disputed,
    MissingContext,
    Opinion,
}

impl ClaimStatus {
    pub fn label(self) -> &'static str {
        match self {
            Self::Corroborated => "✓ Corroborated",
            Self::SingleSource => "◔ Single-Source",
            Self::Disputed => "✕ Disputed",
            Self::MissingContext => "⚠ Missing Context",
            Self::Opinion => "◇ Framing / Opinion",
        }
    }

    pub fn from_str_loose(raw: &str) -> Self {
        let lower = raw.trim().to_ascii_lowercase();
        if lower == "corroborated" {
            return Self::Corroborated;
        }
        if lower == "single_source" || lower == "single-source" || lower == "single source" {
            return Self::SingleSource;
        }
        if lower == "disputed" {
            return Self::Disputed;
        }
        if lower == "missing_context" || lower == "missing-context" || lower == "missing context" {
            return Self::MissingContext;
        }
        if lower == "opinion" {
            return Self::Opinion;
        }
        // Check negative / unverified phrasings before positive substrings so
        // "unverified" or "unconfirmed" never flips to Corroborated.
        if lower.contains("unverified")
            || lower.contains("unconfirmed")
            || lower.contains("not corroborated")
            || lower.contains("not verified")
            || lower.contains("single")
        {
            Self::SingleSource
        } else if lower.contains("disput")
            || lower.contains("contradict")
            || lower.contains("false")
            || lower.contains("refut")
        {
            Self::Disputed
        } else if lower.contains("context")
            || lower.contains("omitt")
            || lower.contains("partial")
            || lower.contains("mislead")
        {
            Self::MissingContext
        } else if lower.contains("opinion")
            || lower.contains("fram")
            || lower.contains("value")
            || lower.contains("speculat")
        {
            Self::Opinion
        } else if lower.contains("corroborat")
            || lower.contains("verified")
            || lower.contains("confirmed")
        {
            Self::Corroborated
        } else {
            Self::SingleSource
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExplanationFit {
    Strong,
    #[default]
    Mixed,
    Weak,
}

impl ExplanationFit {
    pub fn label(self) -> &'static str {
        match self {
            Self::Strong => "Strong fit",
            Self::Mixed => "Mixed fit",
            Self::Weak => "Weak fit",
        }
    }

    pub fn from_str_loose(raw: &str) -> Self {
        let lower = raw.trim().to_ascii_lowercase();
        if lower.contains("strong") || lower.contains("high") || lower.contains("best") {
            Self::Strong
        } else if lower.contains("weak") || lower.contains("low") || lower.contains("poor") {
            Self::Weak
        } else {
            Self::Mixed
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LeadCategory {
    #[default]
    PrimarySource,
    DifferentIncentive,
    AuthorBeat,
    RegistryCheck,
}

impl LeadCategory {
    pub fn label(self) -> &'static str {
        match self {
            Self::PrimarySource => "Go Upstream · Primary Source",
            Self::DifferentIncentive => "Different Incentives · Across the Aisle",
            Self::AuthorBeat => "Author & Beat Trail",
            Self::RegistryCheck => "Public Registry / Verification",
        }
    }

    pub fn from_str_loose(raw: &str) -> Self {
        let lower = raw.trim().to_ascii_lowercase();
        if lower.contains("primary") || lower.contains("upstream") || lower.contains("document") || lower.contains("paper") {
            Self::PrimarySource
        } else if lower.contains("incentive") || lower.contains("aisle") || lower.contains("oppos") || lower.contains("compet") || lower.contains("outlet") {
            Self::DifferentIncentive
        } else if lower.contains("author") || lower.contains("writer") || lower.contains("beat") {
            Self::AuthorBeat
        } else {
            Self::RegistryCheck
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AuditedClaim {
    pub claim: String,
    pub verbatim_quote: String,
    pub status: ClaimStatus,
    pub is_load_bearing: bool,
    pub evidence_note: String,
    pub what_would_change: String,
    pub source_urls: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AuthorDossier {
    pub name: String,
    pub role_and_beat: String,
    pub background: String,
    pub framing_tendency: String,
    pub affiliations_or_incentives: String,
    pub reliability_note: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PublisherDossier {
    pub name: String,
    pub ownership_and_funding: String,
    pub business_model: String,
    pub editorial_lens: String,
    pub audience_and_incentives: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CompetingExplanation {
    pub label: String,
    pub summary: String,
    pub fit: ExplanationFit,
    pub key_evidence: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AdversarialReview {
    pub steelman: String,
    pub red_team: String,
    pub fragility_warning: String,
    pub unstated_assumptions: Vec<String>,
    pub omitted_context: Vec<String>,
    pub rhetoric_flags: Vec<String>,
    pub competing_explanations: Vec<CompetingExplanation>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct InvestigationLead {
    pub category: LeadCategory,
    pub title: String,
    pub why_look: String,
    pub url_or_query: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct InvestigationDossier {
    pub article_id: Option<i64>,
    pub article_title: String,
    pub article_url: String,
    pub purpose_tag: String,
    pub verdict_headline: String,
    pub trigger_context: String,
    pub who_benefits: String,
    pub claims: Vec<AuditedClaim>,
    pub author: AuthorDossier,
    pub publisher: PublisherDossier,
    pub adversarial: AdversarialReview,
    pub leads: Vec<InvestigationLead>,
    pub agent_name: String,
    pub updated_at: String,
}

impl InvestigationDossier {
    pub fn claim_counts(&self) -> (usize, usize, usize, usize) {
        let mut corroborated = 0;
        let mut single_source = 0;
        let mut disputed = 0;
        let mut missing_context = 0;
        for c in &self.claims {
            match c.status {
                ClaimStatus::Corroborated => corroborated += 1,
                ClaimStatus::SingleSource => single_source += 1,
                ClaimStatus::Disputed => disputed += 1,
                ClaimStatus::MissingContext => missing_context += 1,
                ClaimStatus::Opinion => {}
            }
        }
        (corroborated, single_source, disputed, missing_context)
    }

    pub fn unverified_claim_count(&self) -> usize {
        self.claims
            .iter()
            .filter(|c| {
                matches!(
                    c.status,
                    ClaimStatus::SingleSource | ClaimStatus::Disputed | ClaimStatus::MissingContext
                )
            })
            .count()
    }
}

/// Instant local archive context gathered from SQLite (zero network / zero AI wait).
#[derive(Debug, Clone, Default)]
pub struct LocalArchiveContext {
    pub source_article: Option<Article>,
    pub author_other_articles: Vec<Article>,
    pub publisher_other_articles: Vec<Article>,
    pub cross_outlet_related: Vec<Article>,
    pub catalog_alternatives: Vec<CatalogEntry>,
}

/// Pre-built public registry verification links tailored to a story/author/publisher.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegistryLink {
    pub label: &'static str,
    pub subtitle: &'static str,
    pub url: String,
}

pub fn build_registry_links(
    title: &str,
    author: Option<&str>,
    publisher: &str,
    article_url: &str,
) -> Vec<RegistryLink> {
    let topic_q = url_encode(&compact_query(title, 9));
    let mut links = vec![
        RegistryLink {
            label: "Google Scholar",
            subtitle: "Find primary studies & citations",
            url: format!("https://scholar.google.com/scholar?q={topic_q}"),
        },
        RegistryLink {
            label: "SEC EDGAR",
            subtitle: "Corporate filings & disclosures",
            url: format!("https://www.sec.gov/edgar/search/#/q={topic_q}"),
        },
        RegistryLink {
            label: "CourtListener",
            subtitle: "Federal & state court dockets",
            url: format!("https://www.courtlistener.com/?q={topic_q}"),
        },
        RegistryLink {
            label: "OpenCorporates",
            subtitle: "Ownership & company registries",
            url: format!(
                "https://opencorporates.com/companies?q={}",
                url_encode(publisher.trim())
            ),
        },
    ];
    if let Some(a) = author.map(str::trim).filter(|s| !s.is_empty()) {
        links.push(RegistryLink {
            label: "Author Lateral Check",
            subtitle: "Other outlets & commentary on writer",
            url: format!("https://duckduckgo.com/?q={}", url_encode(&format!("\"{a}\" journalism OR author"))),
        });
    }
    if article_url.starts_with("http://") || article_url.starts_with("https://") {
        links.push(RegistryLink {
            label: "Wayback Archive",
            subtitle: "Check edits, retractions, or prior versions",
            url: format!("https://web.archive.org/web/*/{article_url}"),
        });
    }
    links
}

pub fn lead_launch_url(url_or_query: &str) -> String {
    let trimmed = url_or_query.trim();
    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        trimmed.to_string()
    } else {
        format!("https://duckduckgo.com/?q={}", url_encode(trimmed))
    }
}

fn compact_query(text: &str, max_words: usize) -> String {
    text.split_whitespace()
        .map(|w| w.trim_matches(|c: char| !c.is_alphanumeric() && c != '-'))
        .filter(|w| w.len() >= 3)
        .take(max_words)
        .collect::<Vec<_>>()
        .join(" ")
}

fn url_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len() * 2);
    for byte in input.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char);
            }
            b' ' => out.push('+'),
            other => out.push_str(&format!("%{other:02X}")),
        }
    }
    out
}

pub fn ensure_schema(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS research_investigations (
            project_id INTEGER PRIMARY KEY REFERENCES research_projects(id) ON DELETE CASCADE,
            article_id INTEGER,
            payload_json TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );
        ",
    )?;
    Ok(())
}

impl Storage {
    pub fn save_investigation_dossier(
        &self,
        project_id: i64,
        dossier: &InvestigationDossier,
    ) -> Result<()> {
        let json = serde_json::to_string(dossier).context("serializing investigation dossier")?;
        let now = Utc::now().to_rfc3339();
        self.conn.execute(
            "INSERT INTO research_investigations (project_id, article_id, payload_json, updated_at)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(project_id) DO UPDATE SET
               article_id = excluded.article_id,
               payload_json = excluded.payload_json,
               updated_at = excluded.updated_at",
            params![project_id, dossier.article_id, json, now],
        )?;
        Ok(())
    }

    pub fn load_investigation_dossier(&self, project_id: i64) -> Result<Option<InvestigationDossier>> {
        let raw: Option<String> = self
            .conn
            .query_row(
                "SELECT payload_json FROM research_investigations WHERE project_id = ?1",
                params![project_id],
                |row| row.get(0),
            )
            .optional()?;
        let Some(json) = raw else {
            return Ok(None);
        };
        let parsed: InvestigationDossier =
            serde_json::from_str(&json).context("parsing stored investigation dossier")?;
        Ok(Some(parsed))
    }

    pub fn list_articles_by_author(
        &self,
        author: &str,
        exclude_article_id: Option<i64>,
        limit: usize,
    ) -> Result<Vec<Article>> {
        let cleaned = author.trim();
        if cleaned.is_empty() {
            return Ok(Vec::new());
        }
        let exclude = exclude_article_id.unwrap_or(-1);
        let mut stmt = self.conn.prepare(
            "SELECT a.id FROM articles a
             WHERE lower(trim(COALESCE(a.author, ''))) = lower(?1)
               AND a.id != ?2
             ORDER BY a.published_at DESC
             LIMIT ?3",
        )?;
        let ids: Vec<i64> = stmt
            .query_map(params![cleaned, exclude, limit as i64], |r| r.get(0))?
            .filter_map(Result::ok)
            .collect();
        self.get_articles_by_ids(&ids)
    }

    pub fn list_recent_articles_by_feed(
        &self,
        feed_id: i64,
        exclude_article_id: Option<i64>,
        limit: usize,
    ) -> Result<Vec<Article>> {
        let exclude = exclude_article_id.unwrap_or(-1);
        let mut stmt = self.conn.prepare(
            "SELECT a.id FROM articles a
             WHERE a.feed_id = ?1 AND a.id != ?2
             ORDER BY a.published_at DESC
             LIMIT ?3",
        )?;
        let ids: Vec<i64> = stmt
            .query_map(params![feed_id, exclude, limit as i64], |r| r.get(0))?
            .filter_map(Result::ok)
            .collect();
        self.get_articles_by_ids(&ids)
    }

    /// Loads instant local provenance context for an article: other stories by the same writer,
    /// recent pieces by the same publisher, related stories across different feeds, and
    /// alternative curated outlets from the Newsstand catalog.
    pub fn load_local_archive_context(
        &self,
        article_id: i64,
        subscribed_urls: &std::collections::HashSet<String>,
    ) -> Result<LocalArchiveContext> {
        let Some(article) = self.get_article_by_id(article_id)? else {
            return Ok(LocalArchiveContext::default());
        };

        let author_other_articles = match article.author.as_deref() {
            Some(a) if !a.trim().is_empty() => {
                self.list_articles_by_author(a, Some(article.id), 8)?
            }
            _ => Vec::new(),
        };

        let publisher_other_articles =
            self.list_recent_articles_by_feed(article.feed_id, Some(article.id), 8)?;

        let related_ids: Vec<i64> = self
            .find_related_articles(article.id, 6)
            .unwrap_or_default()
            .into_iter()
            .map(|h| h.article_id)
            .collect();
        let cross_outlet_related = self.get_articles_by_ids(&related_ids).unwrap_or_default();

        // Cross-match alternative outlets in Newsstand catalog for "Read Across Different Incentives".
        let cat_filter = if article.feed_category.trim().is_empty() {
            None
        } else {
            Some(article.feed_category.as_str())
        };
        let is_subscribed = |url: &str| -> bool {
            let norm = url.trim().trim_end_matches('/').to_lowercase();
            if subscribed_urls.contains(&norm) || subscribed_urls.contains(url) {
                return true;
            }
            if let Some(shorts_free) = youtube_shorts_free_url(url) {
                let sf_norm = shorts_free.trim().trim_end_matches('/').to_lowercase();
                if subscribed_urls.contains(&sf_norm) || subscribed_urls.contains(&shorts_free) {
                    return true;
                }
            }
            false
        };
        let mut catalog_alternatives: Vec<CatalogEntry> = self
            .list_catalog(cat_filter, "")
            .unwrap_or_default()
            .into_iter()
            .filter(|entry| {
                !entry.title.eq_ignore_ascii_case(&article.feed_title) && !is_subscribed(&entry.url)
            })
            .take(6)
            .collect();
        if catalog_alternatives.is_empty() {
            catalog_alternatives = self
                .list_catalog(None, &compact_query(&article.title, 3))
                .unwrap_or_default()
                .into_iter()
                .filter(|entry| {
                    !entry.title.eq_ignore_ascii_case(&article.feed_title)
                        && !is_subscribed(&entry.url)
                })
                .take(6)
                .collect();
        }

        Ok(LocalArchiveContext {
            source_article: Some(article),
            author_other_articles,
            publisher_other_articles,
            cross_outlet_related,
            catalog_alternatives,
        })
    }
}

pub const INVESTIGATION_JSON_SCHEMA: &str = r#"{
  "type": "object",
  "additionalProperties": false,
  "required": [
    "purpose_tag",
    "verdict_headline",
    "trigger_context",
    "who_benefits",
    "claims",
    "author",
    "publisher",
    "adversarial",
    "leads"
  ],
  "properties": {
    "purpose_tag": { "type": "string" },
    "verdict_headline": { "type": "string" },
    "trigger_context": { "type": "string" },
    "who_benefits": { "type": "string" },
    "claims": {
      "type": "array",
      "items": {
        "type": "object",
        "additionalProperties": false,
        "required": ["claim", "verbatim_quote", "status", "is_load_bearing", "evidence_note", "what_would_change", "source_urls"],
        "properties": {
          "claim": { "type": "string" },
          "verbatim_quote": { "type": "string" },
          "status": {
            "type": "string",
            "enum": ["corroborated", "single_source", "disputed", "missing_context", "opinion"]
          },
          "is_load_bearing": { "type": "boolean" },
          "evidence_note": { "type": "string" },
          "what_would_change": { "type": "string" },
          "source_urls": { "type": "array", "items": { "type": "string" } }
        }
      }
    },
    "author": {
      "type": "object",
      "additionalProperties": false,
      "required": ["name", "role_and_beat", "background", "framing_tendency", "affiliations_or_incentives", "reliability_note"],
      "properties": {
        "name": { "type": "string" },
        "role_and_beat": { "type": "string" },
        "background": { "type": "string" },
        "framing_tendency": { "type": "string" },
        "affiliations_or_incentives": { "type": "string" },
        "reliability_note": { "type": "string" }
      }
    },
    "publisher": {
      "type": "object",
      "additionalProperties": false,
      "required": ["name", "ownership_and_funding", "business_model", "editorial_lens", "audience_and_incentives"],
      "properties": {
        "name": { "type": "string" },
        "ownership_and_funding": { "type": "string" },
        "business_model": { "type": "string" },
        "editorial_lens": { "type": "string" },
        "audience_and_incentives": { "type": "string" }
      }
    },
    "adversarial": {
      "type": "object",
      "additionalProperties": false,
      "required": ["steelman", "red_team", "fragility_warning", "unstated_assumptions", "omitted_context", "rhetoric_flags", "competing_explanations"],
      "properties": {
        "steelman": { "type": "string" },
        "red_team": { "type": "string" },
        "fragility_warning": { "type": "string" },
        "unstated_assumptions": { "type": "array", "items": { "type": "string" } },
        "omitted_context": { "type": "array", "items": { "type": "string" } },
        "rhetoric_flags": { "type": "array", "items": { "type": "string" } },
        "competing_explanations": {
          "type": "array",
          "items": {
            "type": "object",
            "additionalProperties": false,
            "required": ["label", "summary", "fit", "key_evidence"],
            "properties": {
              "label": { "type": "string" },
              "summary": { "type": "string" },
              "fit": {
                "type": "string",
                "enum": ["strong", "mixed", "weak"]
              },
              "key_evidence": { "type": "string" }
            }
          }
        }
      }
    },
    "leads": {
      "type": "array",
      "items": {
        "type": "object",
        "additionalProperties": false,
        "required": ["category", "title", "why_look", "url_or_query"],
        "properties": {
          "category": {
            "type": "string",
            "enum": ["primary_source", "different_incentive", "author_beat", "registry_check"]
          },
          "title": { "type": "string" },
          "why_look": { "type": "string" },
          "url_or_query": { "type": "string" }
        }
      }
    }
  }
}"#;

pub fn build_investigation_prompt(ctx: &LocalArchiveContext) -> Result<String> {
    let Some(article) = &ctx.source_article else {
        return Err(anyhow!("no source article selected to investigate"));
    };
    let body: String = article
        .effective_content_text()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(5500)
        .collect();

    let author_name = article
        .author
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Unknown / Staff");

    let mut archive_notes = String::new();
    if !ctx.author_other_articles.is_empty() {
        archive_notes.push_str("\nOTHER RECENT REPORTING BY THIS AUTHOR IN USER'S ARCHIVE:\n");
        for a in ctx.author_other_articles.iter().take(6) {
            archive_notes.push_str(&format!(
                "- [{}] {} ({})\n",
                a.published_at.format("%Y-%m-%d"),
                a.title,
                a.feed_title
            ));
        }
    }
    if !ctx.publisher_other_articles.is_empty() {
        archive_notes.push_str("\nOTHER RECENT STORIES FROM THIS PUBLISHER IN USER'S ARCHIVE:\n");
        for a in ctx.publisher_other_articles.iter().take(6) {
            archive_notes.push_str(&format!(
                "- [{}] {}\n",
                a.published_at.format("%Y-%m-%d"),
                a.title
            ));
        }
    }
    if !ctx.cross_outlet_related.is_empty() {
        archive_notes.push_str("\nRELATED STORIES FROM OTHER OUTLETS IN USER'S ARCHIVE:\n");
        for a in ctx.cross_outlet_related.iter().take(5) {
            archive_notes.push_str(&format!(
                "- [{}] {} — {} ({})\n",
                a.published_at.format("%Y-%m-%d"),
                a.feed_title,
                a.title,
                a.url
            ));
        }
    }

    Ok(format!(
        "You are an investigative fact-checking editor applying Stanford Lateral Reading (SIFT), \
Analysis of Competing Hypotheses (ACH), and adversarial Red-Team review for an everyday reader.\n\
Use web search where helpful to verify claims, check the writer and publisher's ownership/funding/track record, \
and locate upstream primary sources (papers, filings, court dockets, original data, or opposing coverage).\n\
Never invent URLs, facts, or quotes; if something cannot be verified, explicitly mark it as `single_source` or say it is unverified.\n\n\
ARTICLE UNDER INVESTIGATION:\n\
Title: {}\n\
Author: {}\n\
Publisher / Feed: {} (Category: {})\n\
Published: {}\n\
URL: {}\n\
Body:\n{}\n{}\n\
Return STRICT JSON only (no markdown fences, no commentary) with:\n\
- `purpose_tag`: one of \"Original Reporting\", \"Analysis\", \"Opinion / Persuasion\", \"Aggregation / Reblog\", \"PR / Launch\", \"Advocacy / Think-Tank\"\n\
- `verdict_headline`: one plain-English sentence summarizing how well-supported the post is and the main caveat\n\
- `trigger_context`: why this piece was published right now (news trigger, cycle, event)\n\
- `who_benefits`: who stands to gain if readers accept this framing\n\
- `claims`: 3 to 6 load-bearing factual claims from the post; `status` must be one of \"corroborated\", \"single_source\", \"disputed\", \"missing_context\", \"opinion\"; `verbatim_quote` must be a short quote from the article; `is_load_bearing` true if the thesis depends on it; `source_urls` only real URLs you verified\n\
- `author`: lateral dossier on the writer (role/beat, background, framing tendency, affiliations/incentives, reliability note)\n\
- `publisher`: lateral dossier on the publisher (ownership & funding, business model, editorial lens, audience & incentives)\n\
- `adversarial`: fair `steelman` (strongest case FOR), tough `red_team` (strongest case AGAINST), `fragility_warning` (which single weak claim breaks the thesis), `unstated_assumptions` (2-4), `omitted_context` (2-4), `rhetoric_flags` (0-4 concrete statistical/framing/sourcing issues), and `competing_explanations` (2-3 ACH hypotheses with `fit`: \"strong\", \"mixed\", or \"weak\")\n\
- `leads`: 4 to 6 specific next places to look; `category` must be one of \"primary_source\", \"different_incentive\", \"author_beat\", \"registry_check\"; `url_or_query` either a verified primary URL or a precise search query.",
        article.title,
        author_name,
        article.feed_title,
        article.feed_category,
        article.published_at.format("%Y-%m-%d %H:%M UTC"),
        article.url,
        body,
        archive_notes
    ))
}

pub fn parse_investigation_dossier(
    raw: &str,
    article: Option<&Article>,
    agent_name: &str,
) -> Result<InvestigationDossier> {
    let val = extract_structured_json_object(raw, |map| {
        map.contains_key("claims")
            || map.contains_key("verdict_headline")
            || map.contains_key("adversarial")
    })
    .context("parsing investigation dossier JSON")?;

    let str_field = |obj: &serde_json::Value, key: &str| -> String {
        obj.get(key)
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .unwrap_or_default()
    };
    let str_vec = |obj: &serde_json::Value, key: &str| -> Vec<String> {
        obj.get(key)
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(|s| s.trim().to_string()))
                    .filter(|s| !s.is_empty())
                    .collect()
            })
            .unwrap_or_default()
    };

    let claims = val
        .get("claims")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|item| {
                    let claim = str_field(item, "claim");
                    if claim.is_empty() {
                        return None;
                    }
                    let source_urls = str_vec(item, "source_urls")
                        .into_iter()
                        .filter(|u| {
                            !u.chars().any(char::is_whitespace)
                                && (u.starts_with("http://") || u.starts_with("https://"))
                        })
                        .collect();
                    Some(AuditedClaim {
                        claim,
                        verbatim_quote: str_field(item, "verbatim_quote"),
                        status: ClaimStatus::from_str_loose(&str_field(item, "status")),
                        is_load_bearing: item
                            .get("is_load_bearing")
                            .and_then(|v| v.as_bool())
                            .unwrap_or(false),
                        evidence_note: str_field(item, "evidence_note"),
                        what_would_change: str_field(item, "what_would_change"),
                        source_urls,
                    })
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();

    let author_v = val.get("author").unwrap_or(&serde_json::Value::Null);
    let author = AuthorDossier {
        name: {
            let n = str_field(author_v, "name");
            if n.is_empty() {
                article
                    .and_then(|a| a.author.clone())
                    .unwrap_or_else(|| "Unknown / Staff".into())
            } else {
                n
            }
        },
        role_and_beat: str_field(author_v, "role_and_beat"),
        background: str_field(author_v, "background"),
        framing_tendency: str_field(author_v, "framing_tendency"),
        affiliations_or_incentives: str_field(author_v, "affiliations_or_incentives"),
        reliability_note: str_field(author_v, "reliability_note"),
    };

    let pub_v = val.get("publisher").unwrap_or(&serde_json::Value::Null);
    let publisher = PublisherDossier {
        name: {
            let n = str_field(pub_v, "name");
            if n.is_empty() {
                article
                    .map(|a| a.feed_title.clone())
                    .unwrap_or_else(|| "Unknown Publisher".into())
            } else {
                n
            }
        },
        ownership_and_funding: str_field(pub_v, "ownership_and_funding"),
        business_model: str_field(pub_v, "business_model"),
        editorial_lens: str_field(pub_v, "editorial_lens"),
        audience_and_incentives: str_field(pub_v, "audience_and_incentives"),
    };

    let adv_v = val.get("adversarial").unwrap_or(&serde_json::Value::Null);
    let competing_explanations = adv_v
        .get("competing_explanations")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|item| {
                    let label = str_field(item, "label");
                    let summary = str_field(item, "summary");
                    if label.is_empty() && summary.is_empty() {
                        return None;
                    }
                    Some(CompetingExplanation {
                        label,
                        summary,
                        fit: ExplanationFit::from_str_loose(&str_field(item, "fit")),
                        key_evidence: str_field(item, "key_evidence"),
                    })
                })
                .collect()
        })
        .unwrap_or_default();

    let adversarial = AdversarialReview {
        steelman: str_field(adv_v, "steelman"),
        red_team: str_field(adv_v, "red_team"),
        fragility_warning: str_field(adv_v, "fragility_warning"),
        unstated_assumptions: str_vec(adv_v, "unstated_assumptions"),
        omitted_context: str_vec(adv_v, "omitted_context"),
        rhetoric_flags: str_vec(adv_v, "rhetoric_flags"),
        competing_explanations,
    };

    let leads = val
        .get("leads")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|item| {
                    let title = str_field(item, "title");
                    if title.is_empty() {
                        return None;
                    }
                    Some(InvestigationLead {
                        category: LeadCategory::from_str_loose(&str_field(item, "category")),
                        title,
                        why_look: str_field(item, "why_look"),
                        url_or_query: str_field(item, "url_or_query"),
                    })
                })
                .collect()
        })
        .unwrap_or_default();

    let verdict_headline = str_field(&val, "verdict_headline");
    if claims.is_empty() && verdict_headline.is_empty() && adversarial.red_team.is_empty() {
        return Err(anyhow!("investigation response contained no findings"));
    }

    Ok(InvestigationDossier {
        article_id: article.map(|a| a.id),
        article_title: article.map(|a| a.title.clone()).unwrap_or_default(),
        article_url: article.map(|a| a.url.clone()).unwrap_or_default(),
        purpose_tag: {
            let p = str_field(&val, "purpose_tag");
            if p.is_empty() { "Analysis".into() } else { p }
        },
        verdict_headline,
        trigger_context: str_field(&val, "trigger_context"),
        who_benefits: str_field(&val, "who_benefits"),
        claims,
        author,
        publisher,
        adversarial,
        leads,
        agent_name: agent_name.to_string(),
        updated_at: Utc::now().to_rfc3339(),
    })
}
