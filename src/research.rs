//! Research projects: topics from a post, links the reader draws,
//! web research on those topics, sourced quotes, a living summary, and longer notes.
//! Everything lives in the same SQLite file.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::PathBuf;

use anyhow::{Context, Result, anyhow, bail};
use chrono::{DateTime, Duration, Utc};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Deserialize;

use crate::feeds::parse_content_blocks;
use crate::graph::extract_concepts;
use crate::models::{ContentBlock, VideoProvider};
use crate::storage::Storage;
use crate::video::detect_video_url;

pub const KIND_PERSON: &str = "person";
pub const KIND_TECHNOLOGY: &str = "technology";
pub const KIND_TOPIC: &str = "topic";
pub const KIND_SCIENTIFIC: &str = "scientific";
pub const KIND_HISTORICAL: &str = "historical";
pub const KIND_MATHEMATICAL: &str = "mathematical";

pub const RELATIONS: &[&str] = &["supports", "part of", "same as", "context", "disputes"];

pub const GRAPH_W: f32 = 520.0;
pub const GRAPH_H: f32 = 340.0;

const WIKIPEDIA_FRESH_DAYS: i64 = 30;
/// Prefix for a saved search link. It is not a quote, and it does not start with a word
/// that a Wikipedia extract can start with.
pub const STORED_LINK_PREFIX: &str = "Stored link: ";
pub const ORIGIN_READING: &str = "reading";
pub const ORIGIN_RELATED: &str = "related";
pub const ORIGIN_WEB: &str = "web";

const MAX_BREAKDOWN_TOPICS: usize = 6;
const CONTEXT_CHARS: usize = 900;
const RELATED_NOTE_CHARS: usize = 600;
const WEB_SOURCE_CAP: usize = 4;
const SUMMARY_CHARS: usize = 4_000;
const SOURCE_BODY_CHARS: usize = 4_500;
const RELATED_BODY_CHARS: usize = 700;
const RELATED_POST_LIMIT: usize = 6;

pub fn is_stored_link_quote(quote: &str) -> bool {
    quote.starts_with(STORED_LINK_PREFIX)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubjectSeed {
    pub norm: String,
    pub display: String,
    pub kind: String,
    pub span: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResearchSubject {
    pub id: i64,
    pub norm: String,
    pub display: String,
    pub kind: String,
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResearchProject {
    pub id: i64,
    pub title: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectEdge {
    pub id: i64,
    pub from_subject_id: i64,
    pub to_subject_id: i64,
    pub relation: String,
    pub from_display: String,
    pub to_display: String,
    pub note: String,
}

/// A video the research page can play, taken from a post or a web source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResearchClip {
    pub url: String,
    pub thumbnail_url: Option<String>,
    pub title: String,
    pub provider: VideoProvider,
    pub context: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ZineTopic {
    pub name: String,
    pub kind: String,
    pub blurb: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ZineLink {
    pub from: String,
    pub relation: String,
    pub to: String,
    pub note: String,
}

/// One printed-style spread of a research project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ZineSpread {
    pub title: String,
    pub dek: String,
    pub topics: Vec<ZineTopic>,
    pub quote: String,
    pub credit: String,
    pub links: Vec<ZineLink>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResearchRecord {
    pub id: i64,
    pub subject_id: i64,
    pub origin: String,
    pub source_title: String,
    pub source_url: String,
    pub quote: String,
    pub retrieved_at: String,
    pub article_id: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectDraft {
    pub body: String,
    pub agent_name: String,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PlacedNode {
    pub subject_id: i64,
    pub display: String,
    pub kind: String,
    pub x: f32,
    pub y: f32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReferenceLink {
    pub origin: String,
    pub source_title: String,
    pub source_url: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WikiSummary {
    pub title: String,
    pub extract: String,
    pub page_url: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProjectView {
    pub subjects: Vec<ResearchSubject>,
    pub edges: Vec<ProjectEdge>,
    pub records: Vec<ResearchRecord>,
    pub draft: Option<ProjectDraft>,
    pub summary: String,
}

/// A post handed to the model: the one being researched, or a related story from the library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResearchPost {
    pub id: i64,
    pub title: String,
    pub url: String,
    pub feed_title: String,
    pub body: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BreakdownRelated {
    pub article_id: i64,
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BreakdownTopic {
    pub name: String,
    pub kind: String,
    pub context: String,
    pub related: Vec<BreakdownRelated>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BreakdownLink {
    pub from: String,
    pub relation: String,
    pub to: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResearchBreakdown {
    pub summary: String,
    pub topics: Vec<BreakdownTopic>,
    pub links: Vec<BreakdownLink>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedBreakdown {
    pub prompt: String,
    pub allowed_ids: Vec<i64>,
    pub source_url: String,
    pub related: Vec<ResearchPost>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebSource {
    pub title: String,
    pub url: String,
    pub quote: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TopicFinding {
    pub topic: String,
    pub context: String,
    pub sources: Vec<WebSource>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkFinding {
    pub from: String,
    pub relation: String,
    pub to: String,
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TopicResearch {
    pub summary: String,
    pub findings: Vec<TopicFinding>,
    pub links: Vec<LinkFinding>,
}

/// What the model is allowed to write about. Topics and links outside this set are dropped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TopicResearchRequest {
    pub prompt: String,
    pub topics: Vec<String>,
    pub links: Vec<(String, String, String)>,
}

pub fn ensure_schema(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS research_subjects (
            id INTEGER PRIMARY KEY,
            norm TEXT NOT NULL UNIQUE,
            display TEXT NOT NULL,
            kind TEXT NOT NULL,
            created_at TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS article_research (
            article_id INTEGER NOT NULL REFERENCES articles(id) ON DELETE CASCADE,
            subject_id INTEGER NOT NULL REFERENCES research_subjects(id) ON DELETE CASCADE,
            span TEXT NOT NULL,
            PRIMARY KEY (article_id, subject_id)
        );
        CREATE TABLE IF NOT EXISTS research_records (
            id INTEGER PRIMARY KEY,
            subject_id INTEGER NOT NULL REFERENCES research_subjects(id) ON DELETE CASCADE,
            origin TEXT NOT NULL,
            source_title TEXT NOT NULL,
            source_url TEXT NOT NULL,
            quote TEXT NOT NULL,
            retrieved_at TEXT NOT NULL,
            article_id INTEGER,
            UNIQUE(subject_id, source_url)
        );
        CREATE TABLE IF NOT EXISTS research_projects (
            id INTEGER PRIMARY KEY,
            title TEXT NOT NULL,
            summary TEXT NOT NULL DEFAULT '',
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS project_subjects (
            project_id INTEGER NOT NULL REFERENCES research_projects(id) ON DELETE CASCADE,
            subject_id INTEGER NOT NULL REFERENCES research_subjects(id) ON DELETE CASCADE,
            note TEXT NOT NULL DEFAULT '',
            PRIMARY KEY (project_id, subject_id)
        );
        CREATE TABLE IF NOT EXISTS project_edges (
            id INTEGER PRIMARY KEY,
            project_id INTEGER NOT NULL REFERENCES research_projects(id) ON DELETE CASCADE,
            from_subject_id INTEGER NOT NULL REFERENCES research_subjects(id) ON DELETE CASCADE,
            to_subject_id INTEGER NOT NULL REFERENCES research_subjects(id) ON DELETE CASCADE,
            relation TEXT NOT NULL,
            note TEXT NOT NULL DEFAULT '',
            UNIQUE(project_id, from_subject_id, to_subject_id, relation)
        );
        CREATE TABLE IF NOT EXISTS project_drafts (
            id INTEGER PRIMARY KEY,
            project_id INTEGER NOT NULL REFERENCES research_projects(id) ON DELETE CASCADE,
            body TEXT NOT NULL,
            agent_name TEXT NOT NULL,
            created_at TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_research_records_subject ON research_records(subject_id);
        CREATE INDEX IF NOT EXISTS idx_project_edges_project ON project_edges(project_id);
        CREATE INDEX IF NOT EXISTS idx_project_drafts_project ON project_drafts(project_id, id);
        ",
    )?;
    Ok(())
}

pub fn normalize_subject(display: &str) -> String {
    display
        .split_whitespace()
        .map(|word| {
            word.trim_matches(|ch: char| matches!(ch, ',' | ';' | ':' | '"' | '\'' | '’' | '.'))
        })
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

pub fn normalize_relation(raw: &str) -> Option<&'static str> {
    let trimmed = raw.trim().to_lowercase();
    RELATIONS.iter().copied().find(|relation| *relation == trimmed)
}

pub fn normalize_research_kind(raw: &str) -> String {
    match raw.trim().to_lowercase().as_str() {
        "person" | "people" => KIND_PERSON.into(),
        "technology" | "tech" => KIND_TECHNOLOGY.into(),
        "scientific" | "science" => KIND_SCIENTIFIC.into(),
        "historical" | "history" => KIND_HISTORICAL.into(),
        "mathematical" | "math" => KIND_MATHEMATICAL.into(),
        _ => KIND_TOPIC.into(),
    }
}

pub fn research_kind_for_concept(kind: &str) -> String {
    match kind {
        "technology" | "acronym" => KIND_TECHNOLOGY.into(),
        "proper_noun" => KIND_PERSON.into(),
        _ => KIND_TOPIC.into(),
    }
}

/// Subjects for one article: local concepts, plus up to three claim-shaped sentences.
pub fn subjects_from_article(title: &str, body: &str) -> Vec<SubjectSeed> {
    let mut seeds = Vec::new();
    for concept in extract_concepts(title, body) {
        if concept.norm.trim().is_empty() {
            continue;
        }
        seeds.push(SubjectSeed {
            norm: concept.norm,
            display: concept.display.clone(),
            kind: research_kind_for_concept(concept.kind),
            span: concept.display,
        });
    }
    let combined = format!("{title}. {body}");
    for claim in claim_spans(&combined) {
        if seeds.iter().any(|seed| seed.norm == claim.norm) {
            continue;
        }
        seeds.push(claim);
        if seeds.iter().filter(|seed| is_claim_kind(&seed.kind)).count() >= 3 {
            break;
        }
    }
    seeds.truncate(16);
    seeds
}

fn is_claim_kind(kind: &str) -> bool {
    matches!(kind, KIND_SCIENTIFIC | KIND_HISTORICAL | KIND_MATHEMATICAL)
}

pub fn claim_spans(text: &str) -> Vec<SubjectSeed> {
    let mut spans = Vec::new();
    for sentence in split_sentences(text) {
        let Some(kind) = claim_kind(&sentence) else {
            continue;
        };
        let display = truncate_chars(&sentence, 180);
        spans.push(SubjectSeed {
            norm: claim_norm(kind, &sentence),
            display,
            kind: kind.into(),
            span: sentence,
        });
        if spans.len() == 3 {
            break;
        }
    }
    spans
}

fn claim_norm(kind: &str, sentence: &str) -> String {
    let words = sentence.split_whitespace().take(8).collect::<Vec<_>>().join(" ");
    format!("{kind}:{}", normalize_subject(&words))
}

fn claim_kind(sentence: &str) -> Option<&'static str> {
    if is_mathematical(sentence) {
        Some(KIND_MATHEMATICAL)
    } else if has_measure(sentence) {
        Some(KIND_SCIENTIFIC)
    } else if has_year(sentence) {
        Some(KIND_HISTORICAL)
    } else {
        None
    }
}

fn is_mathematical(sentence: &str) -> bool {
    let lower = sentence.to_lowercase();
    if lower.contains("theorem") || lower.contains("equation") {
        return true;
    }
    let bytes = sentence.as_bytes();
    for (index, byte) in bytes.iter().enumerate() {
        if *byte != b'=' {
            continue;
        }
        let before = sentence[..index]
            .chars()
            .rev()
            .find(|ch| !ch.is_whitespace());
        let after = sentence[index + 1..]
            .chars()
            .find(|ch| !ch.is_whitespace());
        if before.is_some_and(|ch| ch.is_ascii_alphabetic())
            && after.is_some_and(|ch| ch.is_ascii_alphanumeric())
        {
            return true;
        }
    }
    false
}

fn has_year(sentence: &str) -> bool {
    let bytes = sentence.as_bytes();
    let mut index = 0;
    while index + 4 <= bytes.len() {
        if bytes[index..index + 4].iter().all(|byte| byte.is_ascii_digit()) {
            let before_ok = index == 0 || !bytes[index - 1].is_ascii_digit();
            let after_ok = index + 4 == bytes.len() || !bytes[index + 4].is_ascii_digit();
            if before_ok && after_ok {
                let year: i32 = sentence[index..index + 4].parse().unwrap_or(0);
                if (1000..2100).contains(&year) {
                    return true;
                }
            }
        }
        index += 1;
    }
    false
}

fn has_measure(sentence: &str) -> bool {
    let lower = sentence.to_lowercase();
    let units = ["km/h", "km/s", "m/s", "°c", "kg", "mg", "km", "%", "percent"];
    let bytes = lower.as_bytes();
    for (index, byte) in bytes.iter().enumerate() {
        if !byte.is_ascii_digit() {
            continue;
        }
        let mut window_end = (index + 18).min(lower.len());
        while window_end > index && !lower.is_char_boundary(window_end) {
            window_end -= 1;
        }
        let window = &lower[index..window_end];
        for unit in units {
            let Some(pos) = window.find(unit) else {
                continue;
            };
            let between = &window[..pos];
            if !between
                .chars()
                .all(|ch| ch.is_ascii_digit() || matches!(ch, '.' | ' ' | ','))
            {
                continue;
            }
            let after = pos + unit.len();
            let boundary = window[after..]
                .chars()
                .next()
                .is_none_or(|ch| !ch.is_alphanumeric());
            if boundary {
                return true;
            }
        }
    }
    false
}

fn split_sentences(text: &str) -> Vec<String> {
    let mut sentences = Vec::new();
    let mut buf = String::new();
    let chars: Vec<char> = text.chars().collect();
    for (index, ch) in chars.iter().copied().enumerate() {
        buf.push(ch);
        // 2.5 kg is one measurement, not two sentences.
        if ch == '.' && is_decimal_point(&chars, index) {
            continue;
        }
        if matches!(ch, '.' | '!' | '?' | '\n') {
            push_sentence(&mut sentences, &buf);
            buf.clear();
        }
    }
    push_sentence(&mut sentences, &buf);
    sentences
}

fn is_decimal_point(chars: &[char], index: usize) -> bool {
    index > 0
        && chars[index - 1].is_ascii_digit()
        && chars.get(index + 1).is_some_and(|ch| ch.is_ascii_digit())
}

fn push_sentence(sentences: &mut Vec<String>, raw: &str) {
    let trimmed = raw.trim();
    if trimmed.chars().count() >= 24 {
        sentences.push(trimmed.to_string());
    }
}

fn truncate_chars(input: &str, max_chars: usize) -> String {
    let count = input.chars().count();
    if count <= max_chars {
        return input.to_string();
    }
    let mut out: String = input.chars().take(max_chars.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// Hit-target width. Fewer subjects get a wider label; a full import stays inside the circle.
pub fn research_node_width(count: usize) -> f32 {
    if count <= 6 {
        108.0
    } else if count <= 10 {
        80.0
    } else {
        56.0
    }
}

/// Canvas height. A handful of topics sit in a short row. Larger sets keep the circle.
pub fn research_canvas_height(count: usize) -> f32 {
    if count <= 3 { 148.0 } else { GRAPH_H }
}

pub fn layout_nodes(subjects: &[ResearchSubject]) -> Vec<PlacedNode> {
    let count = subjects.len();
    if count == 0 {
        return Vec::new();
    }
    let height = research_canvas_height(count);
    let cx = GRAPH_W / 2.0;
    let cy = height / 2.0;
    if count == 1 {
        let subject = &subjects[0];
        return vec![PlacedNode {
            subject_id: subject.id,
            display: subject.display.clone(),
            kind: subject.kind.clone(),
            x: cx,
            y: cy,
        }];
    }
    if count == 2 {
        let spread = 130.0;
        return subjects
            .iter()
            .enumerate()
            .map(|(index, subject)| PlacedNode {
                subject_id: subject.id,
                display: subject.display.clone(),
                kind: subject.kind.clone(),
                x: cx + if index == 0 { -spread } else { spread },
                y: cy,
            })
            .collect();
    }
    let node_w = research_node_width(count);
    let radius = ((GRAPH_W - node_w) * 0.5 - 8.0)
        .min((height - 28.0) * 0.5 - 8.0)
        .max(48.0);
    subjects
        .iter()
        .enumerate()
        .map(|(index, subject)| {
            let angle = -std::f32::consts::FRAC_PI_2
                + (index as f32) * std::f32::consts::TAU / (count as f32);
            PlacedNode {
                subject_id: subject.id,
                display: subject.display.clone(),
                kind: subject.kind.clone(),
                x: cx + radius * angle.cos(),
                y: cy + radius * angle.sin(),
            }
        })
        .collect()
}

/// Points along an edge, skipping the endpoints so the dots sit between nodes.
pub fn edge_samples(x1: f32, y1: f32, x2: f32, y2: f32) -> Vec<(f32, f32)> {
    let dx = x2 - x1;
    let dy = y2 - y1;
    let len = (dx * dx + dy * dy).sqrt();
    if len < 12.0 {
        return Vec::new();
    }
    // A short chord still gets a midpoint. Skipping it hid links between nearby subjects.
    let steps = ((len / 14.0).floor() as i32).max(2);
    (1..steps)
        .map(|step| {
            let t = step as f32 / steps as f32;
            (x1 + dx * t, y1 + dy * t)
        })
        .collect()
}

pub fn reference_links(kind: &str, display: &str) -> Vec<ReferenceLink> {
    let query = query_encode(display);
    let wiki_title = path_encode(&display.split_whitespace().collect::<Vec<_>>().join("_"));
    let mut links = vec![
        ReferenceLink {
            origin: "grokipedia".into(),
            source_title: "Grokipedia search".into(),
            source_url: format!("https://grokipedia.com/search?q={query}"),
        },
        ReferenceLink {
            origin: "x".into(),
            source_title: "x.com search".into(),
            source_url: format!("https://x.com/search?q={query}&src=typed_query"),
        },
        ReferenceLink {
            origin: "reference".into(),
            source_title: "Wikipedia".into(),
            source_url: format!("https://en.wikipedia.org/wiki/{wiki_title}"),
        },
        ReferenceLink {
            origin: "reference".into(),
            source_title: "Wikidata".into(),
            source_url: format!("https://www.wikidata.org/w/index.php?search={query}"),
        },
    ];
    match kind {
        KIND_SCIENTIFIC => {
            links.push(reference("Crossref", &format!("https://search.crossref.org/?q={query}")));
            links.push(reference(
                "PubMed",
                &format!("https://pubmed.ncbi.nlm.nih.gov/?term={query}"),
            ));
            links.push(reference(
                "arXiv",
                &format!("https://arxiv.org/search/?query={query}&searchtype=all"),
            ));
        }
        KIND_MATHEMATICAL => {
            links.push(reference("OEIS", &format!("https://oeis.org/search?q={query}")));
        }
        _ => {}
    }
    links
}

fn reference(title: &str, url: &str) -> ReferenceLink {
    ReferenceLink {
        origin: "reference".into(),
        source_title: title.into(),
        source_url: url.into(),
    }
}

pub fn wikipedia_summary_url(display: &str) -> String {
    let title = path_encode(&display.split_whitespace().collect::<Vec<_>>().join("_"));
    format!("https://en.wikipedia.org/api/rest_v1/page/summary/{title}")
}

pub fn parse_wikipedia_summary(body: &str) -> Option<WikiSummary> {
    let value: serde_json::Value = serde_json::from_str(body).ok()?;
    let title = value.get("title")?.as_str()?.trim().to_string();
    let extract = value.get("extract")?.as_str()?.trim().to_string();
    let page_url = value
        .pointer("/content_urls/desktop/page")
        .and_then(|url| url.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if title.is_empty() || extract.is_empty() || page_url.is_empty() {
        return None;
    }
    Some(WikiSummary {
        title,
        extract,
        page_url,
    })
}

pub fn fetch_wikipedia_summary(display: &str) -> Result<WikiSummary> {
    let url = wikipedia_summary_url(display);
    let client = crate::feeds::http_client()?;
    let response = client
        .get(&url)
        .header(reqwest::header::ACCEPT, "application/json")
        .send()
        .with_context(|| format!("fetching Wikipedia summary for {display}"))?;
    if !response.status().is_success() {
        bail!(
            "Wikipedia returned HTTP {} for {display}",
            response.status()
        );
    }
    let mut response = response;
    let mut reader = {
        use std::io::Read;
        (&mut response).take(1024 * 1024)
    };
    let mut buf = Vec::new();
    std::io::Read::read_to_end(&mut reader, &mut buf)
        .context("reading Wikipedia summary")?;
    let text = String::from_utf8_lossy(&buf);
    parse_wikipedia_summary(&text).with_context(|| format!("no Wikipedia extract for {display}"))
}

pub fn wikipedia_is_fresh(retrieved_at: &str, now: DateTime<Utc>) -> bool {
    let Ok(parsed) = DateTime::parse_from_rfc3339(retrieved_at) else {
        return false;
    };
    now.signed_duration_since(parsed.with_timezone(&Utc)) < Duration::days(WIKIPEDIA_FRESH_DAYS)
}

pub fn research_draft_prompt(
    project_title: &str,
    subjects: &[(String, String)],
    edges: &[(String, String, String)],
    quotes: &[(String, String, String)],
) -> String {
    let mut prompt = format!(
        "Write a research note for the project \"{project_title}\".\n\
         The reader linked these subjects. Treat each subject on its own.\n\
         Use the stored quotes below. When you add a finding from search, put the source URL on that sentence.\n\
         Leave a Gaps section for anything the quotes and the search do not settle.\n\
         Do not declare a verdict. Set the article's wording beside the sources.\n\nSubjects:\n"
    );
    for (display, kind) in subjects {
        prompt.push_str(&format!("- {display} ({kind})\n"));
    }
    prompt.push_str("\nLinks the reader drew:\n");
    if edges.is_empty() {
        prompt.push_str("- none yet\n");
    }
    for (from, relation, to) in edges {
        prompt.push_str(&format!("- {from} — {relation} — {to}\n"));
    }
    prompt.push_str("\nStored quotes:\n");
    if quotes.is_empty() {
        prompt.push_str("- none yet\n");
    }
    for (display, quote, url) in quotes {
        prompt.push_str(&format!("- {display}: {quote} ({url})\n"));
    }
    prompt
}

pub const RESEARCH_BREAKDOWN_JSON_SCHEMA: &str = r#"{"type":"object","properties":{"summary":{"type":"string"},"topics":{"type":"array","items":{"type":"object","properties":{"name":{"type":"string"},"kind":{"type":"string","enum":["person","technology","topic","scientific","historical","mathematical"]},"context":{"type":"string"},"related":{"type":"array","items":{"type":"object","properties":{"article_id":{"type":"integer"},"note":{"type":"string"}},"required":["article_id","note"],"additionalProperties":false}}},"required":["name","kind","context","related"],"additionalProperties":false}},"links":{"type":"array","items":{"type":"object","properties":{"from":{"type":"string"},"relation":{"type":"string","enum":["supports","part of","same as","context","disputes"]},"to":{"type":"string"}},"required":["from","relation","to"],"additionalProperties":false}}},"required":["summary","topics","links"],"additionalProperties":false}"#;

pub const RESEARCH_SUMMARY_JSON_SCHEMA: &str = r#"{"type":"object","properties":{"summary":{"type":"string"}},"required":["summary"],"additionalProperties":false}"#;

pub const RESEARCH_TOPICS_JSON_SCHEMA: &str = r#"{"type":"object","properties":{"summary":{"type":"string"},"findings":{"type":"array","items":{"type":"object","properties":{"topic":{"type":"string"},"context":{"type":"string"},"sources":{"type":"array","items":{"type":"object","properties":{"title":{"type":"string"},"url":{"type":"string"},"quote":{"type":"string"}},"required":["title","url","quote"],"additionalProperties":false}}},"required":["topic","context","sources"],"additionalProperties":false}},"links":{"type":"array","items":{"type":"object","properties":{"from":{"type":"string"},"relation":{"type":"string","enum":["supports","part of","same as","context","disputes"]},"to":{"type":"string"},"note":{"type":"string"}},"required":["from","relation","to","note"],"additionalProperties":false}}},"required":["summary","findings","links"],"additionalProperties":false}"#;

#[derive(Debug, Deserialize)]
struct RawBreakdown {
    #[serde(default)]
    summary: String,
    #[serde(default)]
    topics: Vec<RawBreakdownTopic>,
    #[serde(default)]
    links: Vec<RawBreakdownLink>,
}

#[derive(Debug, Deserialize)]
struct RawBreakdownTopic {
    #[serde(default)]
    name: String,
    #[serde(default)]
    kind: String,
    #[serde(default)]
    context: String,
    #[serde(default)]
    related: Vec<RawBreakdownRelated>,
}

#[derive(Debug, Deserialize)]
struct RawBreakdownRelated {
    #[serde(default)]
    article_id: i64,
    #[serde(default)]
    note: String,
}

#[derive(Debug, Deserialize)]
struct RawBreakdownLink {
    #[serde(default)]
    from: String,
    #[serde(default)]
    relation: String,
    #[serde(default)]
    to: String,
}

#[derive(Debug, Deserialize)]
struct RawSummary {
    #[serde(default)]
    summary: String,
}

#[derive(Debug, Deserialize)]
struct RawTopicResearch {
    #[serde(default)]
    summary: String,
    #[serde(default)]
    findings: Vec<RawTopicFinding>,
    #[serde(default)]
    links: Vec<RawTopicLink>,
}

#[derive(Debug, Deserialize)]
struct RawTopicFinding {
    #[serde(default)]
    topic: String,
    #[serde(default)]
    context: String,
    #[serde(default)]
    sources: Vec<RawWebSource>,
}

#[derive(Debug, Deserialize)]
struct RawWebSource {
    #[serde(default)]
    title: String,
    #[serde(default)]
    url: String,
    #[serde(default)]
    quote: String,
}

#[derive(Debug, Deserialize)]
struct RawTopicLink {
    #[serde(default)]
    from: String,
    #[serde(default)]
    relation: String,
    #[serde(default)]
    to: String,
    #[serde(default)]
    note: String,
}

/// Prompt for the first read of a post. The model may cite only the related ids listed here.
pub fn research_breakdown_prompt(
    source: &ResearchPost,
    related: &[ResearchPost],
    existing: &[(String, String)],
    existing_summary: &str,
) -> String {
    let mut prompt = String::from(
        "You are reading one post for a research project in Omafeeds.\n\
Break the post into sensible topics a reader would look up. Attach deep context to each topic.\n\
Link topics only when this post supports the link. Analyze the related posts from this library and say what each one adds.\n\
Write a living summary a person can scan.\n\
Do not run tools. Do not search the web. Do not invent articles, quotes, or URLs.\n\
Return only JSON matching the schema.\n\n\
Rules:\n\
- Name 3 to 6 topics. A topic is something a reader would research, not a keyword dump.\n\
- kind is one of person, technology, topic, scientific, historical, mathematical.\n\
- context says what this post claims about the topic and what is still open. Ground it in the post.\n\
- related may cite only article ids from the RELATED POSTS list, and only when that post bears on the topic. note says what that post adds. Use an empty related list when none of them bear on the topic.\n\
- links use only supports, part of, same as, context, or disputes. from and to are topic names you returned. Skip a link the post does not support.\n\
- summary is a few short paragraphs grounded in this post and those related stories. No verdict.\n\
- If RELATED POSTS says none, say in the summary that the library had no other posts that bore on this one.\n\
- If the project already has topics, extend the work. Keep those topics unless this post is about the same thing under a clearer name.\n\n",
    );
    if !existing.is_empty() {
        prompt.push_str("Topics already in this project:\n");
        for (display, kind) in existing {
            prompt.push_str(&format!("- {display} ({kind})\n"));
        }
        prompt.push('\n');
    }
    if !existing_summary.trim().is_empty() {
        prompt.push_str("Summary already written:\n");
        prompt.push_str(existing_summary.trim());
        prompt.push_str("\n\n");
    }
    prompt.push_str(&format!(
        "POST BEING RESEARCHED [id={}]:\nFeed: {}\nTitle: {}\nURL: {}\n\n{}\n\n",
        source.id,
        source.feed_title,
        source.title,
        source.url,
        source.body
    ));
    prompt.push_str("RELATED POSTS:\n");
    if related.is_empty() {
        prompt.push_str("(none in this library)\n");
    }
    for post in related {
        prompt.push_str(&format!(
            "[id={}] Feed: {} | {} | {}\n{}\n\n",
            post.id, post.feed_title, post.title, post.url, post.body
        ));
    }
    prompt
}

/// Rewrites the living summary from topics, links, and stored quotes. It does not add topics.
pub fn research_summary_prompt(
    project_title: &str,
    topics: &[(String, String, String)],
    edges: &[(String, String, String)],
    quotes: &[(String, String, String)],
) -> String {
    let mut prompt = format!(
        "Rewrite the living research summary for \"{project_title}\".\n\
Use only the topics, links, and stored quotes below. A few short paragraphs a person can scan.\n\
Ground every sentence in that stored research. Do not add topics. Do not search. Do not declare a verdict.\n\
When a quote is from a related post, say what that post adds. When a topic has no quote yet, say what is still open.\n\
Return only JSON with a summary string.\n\nTopics:\n"
    );
    if topics.is_empty() {
        prompt.push_str("- none yet\n");
    }
    for (name, kind, context) in topics {
        if context.is_empty() {
            prompt.push_str(&format!("- {name} ({kind})\n"));
        } else {
            prompt.push_str(&format!("- {name} ({kind}): {context}\n"));
        }
    }
    prompt.push_str("\nLinks:\n");
    if edges.is_empty() {
        prompt.push_str("- none yet\n");
    }
    for (from, relation, to) in edges {
        prompt.push_str(&format!("- {from} — {relation} — {to}\n"));
    }
    prompt.push_str("\nStored quotes:\n");
    if quotes.is_empty() {
        prompt.push_str("- none yet\n");
    }
    for (name, quote, url) in quotes {
        prompt.push_str(&format!("- {name}: {quote} ({url})\n"));
    }
    prompt
}

pub fn parse_research_breakdown(raw: &str, allowed_ids: &[i64]) -> Result<ResearchBreakdown> {
    let parsed = extract_raw_breakdown(raw)?;
    let summary = truncate_chars(parsed.summary.trim(), SUMMARY_CHARS);
    if summary.trim().is_empty() {
        bail!("research breakdown had an empty summary");
    }
    let allowed: HashSet<i64> = allowed_ids.iter().copied().collect();
    let mut topics = Vec::new();
    let mut seen_norms = HashSet::new();
    for topic in parsed.topics {
        let name = truncate_chars(topic.name.trim(), 120);
        let norm = normalize_subject(&name);
        if norm.is_empty() || !seen_norms.insert(norm) {
            continue;
        }
        let mut related = Vec::new();
        let mut seen_articles = HashSet::new();
        for item in topic.related {
            if item.article_id == 0
                || !allowed.contains(&item.article_id)
                || !seen_articles.insert(item.article_id)
            {
                continue;
            }
            let note = item.note.trim();
            if note.is_empty() {
                continue;
            }
            related.push(BreakdownRelated {
                article_id: item.article_id,
                note: truncate_chars(note, RELATED_NOTE_CHARS),
            });
        }
        topics.push(BreakdownTopic {
            name,
            kind: normalize_research_kind(&topic.kind),
            context: truncate_chars(topic.context.trim(), CONTEXT_CHARS),
            related,
        });
        if topics.len() == MAX_BREAKDOWN_TOPICS {
            break;
        }
    }
    if topics.is_empty() {
        bail!("research breakdown named no topics");
    }
    let names: HashSet<String> = topics
        .iter()
        .map(|topic| normalize_subject(&topic.name))
        .collect();
    let mut links = Vec::new();
    let mut seen_links = HashSet::new();
    for link in parsed.links {
        let from = normalize_subject(&link.from);
        let to = normalize_subject(&link.to);
        let Some(relation) = normalize_relation(&link.relation) else {
            continue;
        };
        if from.is_empty() || to.is_empty() || from == to {
            continue;
        }
        if !names.contains(&from) || !names.contains(&to) {
            continue;
        }
        if !seen_links.insert((from.clone(), relation, to.clone())) {
            continue;
        }
        links.push(BreakdownLink {
            from,
            relation: relation.to_string(),
            to,
        });
    }
    Ok(ResearchBreakdown {
        summary,
        topics,
        links,
    })
}

pub fn parse_research_summary(raw: &str) -> Result<String> {
    let parsed = extract_raw_summary(raw)?;
    let summary = truncate_chars(parsed.summary.trim(), SUMMARY_CHARS);
    if summary.trim().is_empty() {
        bail!("research summary was empty");
    }
    Ok(summary)
}

/// Asks the model to search the web for every listed topic and every listed link.
/// `topics` is (display, note already stored). `links` is (from, relation, to, note).
/// `quotes` is (topic, quote, url) already stored from the post or an earlier search.
pub fn research_topics_prompt(
    title: &str,
    topics: &[(String, String)],
    links: &[(String, String, String, String)],
    quotes: &[(String, String, String)],
) -> String {
    let mut prompt = format!(
        "Research the topics in \"{title}\" for an Omafeeds research project.\n\
Use web search and page fetches. Do not use the shell. Do not edit files.\n\
Research every listed topic, even when this library has no matching story.\n\
Research every listed link: what reliable sources say about how the two topics relate.\n\
A reader may have added a topic, or a link, that is not in their subscriptions. \
Find that context on the internet when it exists.\n\
If nothing solid turns up for a topic, say so in its context and return no sources for it.\n\
Do not invent URLs, quotes, or topics. Do not add a topic that is not in the list. \
Do not add a link that is not in the list.\n\
Use the exact topic names given.\n\
Each source needs a title, the http or https URL of a page you actually opened, and a short quote from that page.\n\
Context is a short paragraph grounded in those sources.\n\
A link note says what the sources show about that relation.\n\
The summary is a few short paragraphs a person can scan. No verdict.\n\
Quotes already stored from the post or from earlier web research are below. Extend them.\n\
Your final message is only JSON matching the schema.\n\nTopics:\n"
    );
    if topics.is_empty() {
        prompt.push_str("- none\n");
    }
    for (name, note) in topics {
        if note.trim().is_empty() {
            prompt.push_str(&format!("- {name}\n"));
        } else {
            prompt.push_str(&format!("- {name}: {note}\n"));
        }
    }
    prompt.push_str("\nLinks:\n");
    if links.is_empty() {
        prompt.push_str("- none yet\n");
    }
    for (from, relation, to, note) in links {
        if note.trim().is_empty() {
            prompt.push_str(&format!("- {from} — {relation} — {to}\n"));
        } else {
            prompt.push_str(&format!("- {from} — {relation} — {to}: {note}\n"));
        }
    }
    prompt.push_str("\nAlready stored:\n");
    if quotes.is_empty() {
        prompt.push_str("- none yet\n");
    }
    for (name, quote, url) in quotes {
        prompt.push_str(&format!("- {name}: {quote} ({url})\n"));
    }
    prompt
}

/// Keeps findings and link notes that match the topics and links sent to the model.
/// Drops invented topics, bad URLs, and links that are not already in the project.
pub fn parse_topic_research(
    raw: &str,
    allowed_topics: &[String],
    allowed_links: &[(String, String, String)],
) -> Result<TopicResearch> {
    let parsed = extract_raw_topic_research(raw)?;
    let summary = truncate_chars(parsed.summary.trim(), SUMMARY_CHARS);
    let allowed: HashMap<String, String> = allowed_topics
        .iter()
        .filter_map(|name| {
            let norm = normalize_subject(name);
            if norm.is_empty() {
                None
            } else {
                Some((norm, name.clone()))
            }
        })
        .collect();
    let allowed_link_keys: HashSet<(String, String, String)> = allowed_links
        .iter()
        .filter_map(|(from, relation, to)| {
            let from = normalize_subject(from);
            let to = normalize_subject(to);
            let relation = normalize_relation(relation)?.to_string();
            if from.is_empty() || to.is_empty() || from == to {
                return None;
            }
            Some((from, relation, to))
        })
        .collect();

    let mut findings = Vec::new();
    let mut seen_topics = HashSet::new();
    for finding in parsed.findings {
        let norm = normalize_subject(&finding.topic);
        let Some(display) = allowed.get(&norm) else {
            continue;
        };
        if !seen_topics.insert(norm) {
            continue;
        }
        let context = truncate_chars(finding.context.trim(), CONTEXT_CHARS);
        let mut sources = Vec::new();
        let mut seen_urls = HashSet::new();
        for source in finding.sources {
            if sources.len() == WEB_SOURCE_CAP {
                break;
            }
            let url = source.url.trim();
            if !is_http_url(url) {
                continue;
            }
            let quote = truncate_chars(source.quote.trim(), RELATED_NOTE_CHARS);
            if quote.trim().is_empty() || !seen_urls.insert(url.to_string()) {
                continue;
            }
            let title = source.title.trim();
            sources.push(WebSource {
                title: if title.is_empty() {
                    "Web".to_string()
                } else {
                    truncate_chars(title, 180)
                },
                url: url.to_string(),
                quote,
            });
        }
        if context.trim().is_empty() && sources.is_empty() {
            continue;
        }
        findings.push(TopicFinding {
            topic: display.clone(),
            context,
            sources,
        });
    }

    let mut links = Vec::new();
    let mut seen_links = HashSet::new();
    for link in parsed.links {
        let from_norm = normalize_subject(&link.from);
        let to_norm = normalize_subject(&link.to);
        let Some(relation) = normalize_relation(&link.relation) else {
            continue;
        };
        let note = truncate_chars(link.note.trim(), RELATED_NOTE_CHARS);
        if note.trim().is_empty() {
            continue;
        }
        let Some(from_display) = allowed.get(&from_norm) else {
            continue;
        };
        let Some(to_display) = allowed.get(&to_norm) else {
            continue;
        };
        let key = (from_norm, relation.to_string(), to_norm);
        if !allowed_link_keys.contains(&key) || !seen_links.insert(key) {
            continue;
        }
        links.push(LinkFinding {
            from: from_display.clone(),
            relation: relation.to_string(),
            to: to_display.clone(),
            note,
        });
    }

    if findings.is_empty() && summary.trim().is_empty() {
        bail!("web research returned nothing to store");
    }
    Ok(TopicResearch {
        summary,
        findings,
        links,
    })
}

fn is_http_url(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    (lower.starts_with("https://") || lower.starts_with("http://"))
        && lower.len() > "https://".len()
        && !url.chars().any(char::is_whitespace)
}

fn extract_raw_breakdown(raw: &str) -> Result<RawBreakdown> {
    let trimmed = raw.trim();
    if let Ok(value) = serde_json::from_str::<serde_json::Value>(trimmed)
        && let Some(resp) = breakdown_from_value(&value)?
    {
        return Ok(resp);
    }
    if let Some(obj_slice) = crate::agent::extract_json_object(trimmed)
        && let Ok(value) = serde_json::from_str::<serde_json::Value>(obj_slice)
        && let Some(resp) = breakdown_from_value(&value)?
    {
        return Ok(resp);
    }
    bail!("agent response did not contain a research breakdown")
}

fn breakdown_from_value(value: &serde_json::Value) -> Result<Option<RawBreakdown>> {
    match value {
        serde_json::Value::Object(map) => {
            if map.get("is_error").and_then(|item| item.as_bool()) == Some(true) {
                let msg = map
                    .get("result")
                    .or_else(|| map.get("text"))
                    .or_else(|| map.get("error"))
                    .and_then(|item| item.as_str())
                    .unwrap_or("unknown agent error");
                return Err(anyhow!("Agent returned an error: {msg}"));
            }
            if map.contains_key("summary") || map.contains_key("topics") {
                let resp: RawBreakdown = serde_json::from_value(value.clone())
                    .context("parsing research breakdown JSON")?;
                return Ok(Some(resp));
            }
            for key in ["structured_output", "structuredOutput"] {
                if let Some(inner) = map.get(key)
                    && !inner.is_null()
                    && let Some(resp) = breakdown_from_value(inner)?
                {
                    return Ok(Some(resp));
                }
            }
            for key in ["result", "text"] {
                if let Some(text) = map.get(key).and_then(|item| item.as_str())
                    && !text.trim().is_empty()
                    && let Ok(resp) = extract_raw_breakdown(text)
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
            match extract_raw_breakdown(text) {
                Ok(resp) => Ok(Some(resp)),
                Err(_) => Ok(None),
            }
        }
        _ => Ok(None),
    }
}

fn extract_raw_summary(raw: &str) -> Result<RawSummary> {
    let trimmed = raw.trim();
    if let Ok(value) = serde_json::from_str::<serde_json::Value>(trimmed)
        && let Some(resp) = summary_from_value(&value)?
    {
        return Ok(resp);
    }
    if let Some(obj_slice) = crate::agent::extract_json_object(trimmed)
        && let Ok(value) = serde_json::from_str::<serde_json::Value>(obj_slice)
        && let Some(resp) = summary_from_value(&value)?
    {
        return Ok(resp);
    }
    bail!("agent response did not contain a research summary")
}

fn summary_from_value(value: &serde_json::Value) -> Result<Option<RawSummary>> {
    match value {
        serde_json::Value::Object(map) => {
            if map.get("is_error").and_then(|item| item.as_bool()) == Some(true) {
                let msg = map
                    .get("result")
                    .or_else(|| map.get("text"))
                    .or_else(|| map.get("error"))
                    .and_then(|item| item.as_str())
                    .unwrap_or("unknown agent error");
                return Err(anyhow!("Agent returned an error: {msg}"));
            }
            if map.contains_key("summary") {
                let resp: RawSummary = serde_json::from_value(value.clone())
                    .context("parsing research summary JSON")?;
                return Ok(Some(resp));
            }
            for key in ["structured_output", "structuredOutput"] {
                if let Some(inner) = map.get(key)
                    && !inner.is_null()
                    && let Some(resp) = summary_from_value(inner)?
                {
                    return Ok(Some(resp));
                }
            }
            for key in ["result", "text"] {
                if let Some(text) = map.get(key).and_then(|item| item.as_str())
                    && !text.trim().is_empty()
                    && let Ok(resp) = extract_raw_summary(text)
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
            match extract_raw_summary(text) {
                Ok(resp) => Ok(Some(resp)),
                Err(_) => Ok(None),
            }
        }
        _ => Ok(None),
    }
}

fn extract_raw_topic_research(raw: &str) -> Result<RawTopicResearch> {
    let trimmed = raw.trim();
    if let Ok(value) = serde_json::from_str::<serde_json::Value>(trimmed)
        && let Some(resp) = topic_research_from_value(&value)?
    {
        return Ok(resp);
    }
    if let Some(obj_slice) = crate::agent::extract_json_object(trimmed)
        && let Ok(value) = serde_json::from_str::<serde_json::Value>(obj_slice)
        && let Some(resp) = topic_research_from_value(&value)?
    {
        return Ok(resp);
    }
    bail!("agent response did not contain topic research")
}

fn topic_research_from_value(value: &serde_json::Value) -> Result<Option<RawTopicResearch>> {
    match value {
        serde_json::Value::Object(map) => {
            if map.get("is_error").and_then(|item| item.as_bool()) == Some(true) {
                let msg = map
                    .get("result")
                    .or_else(|| map.get("text"))
                    .or_else(|| map.get("error"))
                    .and_then(|item| item.as_str())
                    .unwrap_or("unknown agent error");
                return Err(anyhow!("Agent returned an error: {msg}"));
            }
            let looks_like_research = map.contains_key("findings")
                || (map.contains_key("summary") && !map.contains_key("topics"));
            if looks_like_research {
                let resp: RawTopicResearch = serde_json::from_value(value.clone())
                    .context("parsing topic research JSON")?;
                return Ok(Some(resp));
            }
            for key in ["structured_output", "structuredOutput"] {
                if let Some(inner) = map.get(key)
                    && !inner.is_null()
                    && let Some(resp) = topic_research_from_value(inner)?
                {
                    return Ok(Some(resp));
                }
            }
            for key in ["result", "text"] {
                if let Some(text) = map.get(key).and_then(|item| item.as_str())
                    && !text.trim().is_empty()
                    && let Ok(resp) = extract_raw_topic_research(text)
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
            match extract_raw_topic_research(text) {
                Ok(resp) => Ok(Some(resp)),
                Err(_) => Ok(None),
            }
        }
        _ => Ok(None),
    }
}

pub fn infographic_svg(
    title: &str,
    nodes: &[PlacedNode],
    edges: &[ProjectEdge],
    quotes: &[(String, String)],
) -> String {
    let mut body = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"720\" height=\"640\" viewBox=\"0 0 720 640\">\n\
         <rect width=\"720\" height=\"640\" fill=\"#111318\"/>\n\
         <text x=\"28\" y=\"36\" fill=\"#f4f1ea\" font-size=\"20\" font-family=\"sans-serif\">{}</text>\n",
        xml_escape(title)
    );
    for edge in edges {
        let Some(from) = nodes.iter().find(|node| node.subject_id == edge.from_subject_id) else {
            continue;
        };
        let Some(to) = nodes.iter().find(|node| node.subject_id == edge.to_subject_id) else {
            continue;
        };
        body.push_str(&format!(
            "<line x1=\"{:.1}\" y1=\"{:.1}\" x2=\"{:.1}\" y2=\"{:.1}\" stroke=\"#8d8678\" stroke-width=\"1.5\"/>\n",
            from.x + 28.0,
            from.y + 56.0,
            to.x + 28.0,
            to.y + 56.0
        ));
    }
    for node in nodes {
        let color = kind_hex(&node.kind);
        body.push_str(&format!(
            "<circle cx=\"{:.1}\" cy=\"{:.1}\" r=\"18\" fill=\"{color}\"/>\n\
             <text x=\"{:.1}\" y=\"{:.1}\" fill=\"#f4f1ea\" font-size=\"12\" font-family=\"sans-serif\">{}</text>\n",
            node.x + 28.0,
            node.y + 56.0,
            node.x + 52.0,
            node.y + 60.0,
            xml_escape(&truncate_chars(&node.display, 42))
        ));
    }
    body.push_str("<text x=\"28\" y=\"420\" fill=\"#c8c2b4\" font-size=\"13\" font-family=\"sans-serif\">Sources</text>\n");
    for (index, (source, quote)) in quotes.iter().take(6).enumerate() {
        let y = 444 + index * 28;
        let line = truncate_chars(&format!("{source}: {quote}"), 90);
        body.push_str(&format!(
            "<text x=\"28\" y=\"{y}\" fill=\"#f4f1ea\" font-size=\"12\" font-family=\"sans-serif\">{}</text>\n",
            xml_escape(&line)
        ));
    }
    body.push_str("</svg>\n");
    body
}

fn kind_hex(kind: &str) -> &'static str {
    match kind {
        KIND_PERSON => "#d16ba5",
        KIND_TECHNOLOGY => "#5ec8d8",
        KIND_SCIENTIFIC => "#7dce82",
        KIND_HISTORICAL => "#e0b15a",
        KIND_MATHEMATICAL => "#7aa2f7",
        _ => "#d87b4a",
    }
}

fn xml_escape(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn query_encode(input: &str) -> String {
    let mut out = String::new();
    for byte in input.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char);
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

fn path_encode(input: &str) -> String {
    let mut out = String::new();
    for byte in input.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char);
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

pub fn infographic_path(project_id: i64) -> PathBuf {
    Storage::default_db_path()
        .parent()
        .unwrap_or(std::path::Path::new("."))
        .join(format!("research-{project_id}.svg"))
}

pub fn write_infographic(project_id: i64, svg: &str) -> Result<PathBuf> {
    let path = infographic_path(project_id);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("creating {}", parent.display()))?;
    }
    fs::write(&path, svg).with_context(|| format!("writing {}", path.display()))?;
    Ok(path)
}

const ZINE_TOPICS: usize = 6;
const ZINE_LINKS: usize = 4;
const CLIP_CAP: usize = 6;

/// Videos embedded in one post. The page URL is included when it is itself a video.
pub fn clips_in_article(context: &str, html: &str, text: &str, page_url: &str) -> Vec<ResearchClip> {
    let base = if page_url.trim().is_empty() {
        None
    } else {
        Some(page_url)
    };
    let blocks = parse_content_blocks(html, text, base);
    let mut clips = Vec::new();
    let mut seen = HashSet::new();
    for block in blocks {
        let ContentBlock::Video {
            url,
            thumbnail_url,
            title,
            provider,
        } = block
        else {
            continue;
        };
        if !seen.insert(url.clone()) {
            continue;
        }
        let title = title
            .filter(|item| !item.trim().is_empty())
            .unwrap_or_else(|| context.to_string());
        clips.push(ResearchClip {
            url,
            thumbnail_url,
            title,
            provider,
            context: context.to_string(),
        });
    }
    clips
}

/// A zine spread from the topics, links, summary, and stored quotes already in the project.
pub fn build_zine_spread(
    title: &str,
    summary: &str,
    subjects: &[ResearchSubject],
    edges: &[ProjectEdge],
    quotes: &[(String, String)],
) -> ZineSpread {
    let title = {
        let trimmed = title.trim();
        if trimmed.is_empty() {
            "Research".to_string()
        } else {
            truncate_chars(trimmed, 120)
        }
    };
    let dek = summary
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(|line| truncate_chars(line, 180))
        .unwrap_or_default();
    let topics = subjects
        .iter()
        .take(ZINE_TOPICS)
        .map(|subject| ZineTopic {
            name: subject.display.clone(),
            kind: subject.kind.clone(),
            blurb: truncate_chars(subject.note.trim(), 140),
        })
        .collect();
    let (credit, quote) = quotes
        .iter()
        .find(|(_, text)| !text.trim().is_empty())
        .map(|(credit, text)| {
            (
                truncate_chars(credit.trim(), 80),
                truncate_chars(text.trim(), 280),
            )
        })
        .unwrap_or_default();
    let links = edges
        .iter()
        .take(ZINE_LINKS)
        .map(|edge| ZineLink {
            from: edge.from_display.clone(),
            relation: edge.relation.clone(),
            to: edge.to_display.clone(),
            note: truncate_chars(edge.note.trim(), 160),
        })
        .collect();
    ZineSpread {
        title,
        dek,
        topics,
        quote,
        credit,
        links,
    }
}

pub fn zine_has_spread(spread: &ZineSpread) -> bool {
    !spread.topics.is_empty() || !spread.quote.is_empty() || !spread.links.is_empty()
}

/// A printable zine page for the same spread shown on the research view.
pub fn zine_svg(spread: &ZineSpread) -> String {
    let mut parts = Vec::new();
    let mut y = 52.0_f32;
    parts.push(svg_text(32.0, y, 12, "#e25b2a", true, "ZINE"));
    y += 36.0;
    parts.push(svg_text(
        32.0,
        y,
        28,
        "#f4efe4",
        true,
        &truncate_chars(&spread.title, 42),
    ));
    for line in wrap_lines(&spread.dek, 78).into_iter().take(3) {
        y += 22.0;
        parts.push(svg_text(32.0, y, 14, "#b7b0a4", false, &line));
    }
    if !spread.topics.is_empty() {
        y += 28.0;
        let card_w = 226.0_f32;
        let card_h = 96.0_f32;
        let gap = 12.0_f32;
        for (index, topic) in spread.topics.iter().enumerate() {
            let col = (index % 3) as f32;
            let row = (index / 3) as f32;
            let x = 32.0 + col * (card_w + gap);
            let top = y + row * (card_h + gap);
            let fill = kind_hex(&topic.kind);
            parts.push(format!(
                "<rect x=\"{x:.0}\" y=\"{top:.0}\" width=\"{card_w:.0}\" height=\"{card_h:.0}\" fill=\"{fill}\" fill-opacity=\"0.18\" stroke=\"{fill}\"/>"
            ));
            parts.push(svg_text(
                x + 12.0,
                top + 22.0,
                11,
                fill,
                true,
                &topic.kind.to_uppercase(),
            ));
            parts.push(svg_text(
                x + 12.0,
                top + 46.0,
                15,
                "#f4efe4",
                true,
                &truncate_chars(&topic.name, 24),
            ));
            if !topic.blurb.is_empty()
                && let Some(line) = wrap_lines(&topic.blurb, 32).into_iter().next()
            {
                parts.push(svg_text(x + 12.0, top + 70.0, 11, "#d9d3c7", false, &line));
            }
        }
        let rows = spread.topics.len().div_ceil(3) as f32;
        y += rows * (card_h + gap);
    }
    if !spread.quote.is_empty() {
        y += 8.0;
        let lines = wrap_lines(&spread.quote, 68);
        let box_h =
            36.0 + lines.len() as f32 * 20.0 + if spread.credit.is_empty() { 8.0 } else { 24.0 };
        parts.push(format!(
            "<rect x=\"32\" y=\"{y:.0}\" width=\"696\" height=\"{box_h:.0}\" fill=\"#1c1916\" stroke=\"#3a342c\"/>"
        ));
        parts.push(format!(
            "<rect x=\"32\" y=\"{y:.0}\" width=\"6\" height=\"{box_h:.0}\" fill=\"#e25b2a\"/>"
        ));
        let mut line_y = y + 28.0;
        for line in &lines {
            parts.push(svg_text(52.0, line_y, 15, "#f4efe4", false, line));
            line_y += 20.0;
        }
        if !spread.credit.is_empty() {
            parts.push(svg_text(
                52.0,
                line_y + 4.0,
                12,
                "#b7b0a4",
                false,
                &format!("— {}", spread.credit),
            ));
        }
        y += box_h + 16.0;
    }
    for link in &spread.links {
        y += 22.0;
        let label = format!("{}  {}  {}", link.from, link.relation, link.to);
        parts.push(svg_text(
            32.0,
            y,
            13,
            "#f4efe4",
            false,
            &truncate_chars(&label, 78),
        ));
        if !link.note.is_empty() {
            y += 16.0;
            parts.push(svg_text(
                32.0,
                y,
                12,
                "#b7b0a4",
                false,
                &truncate_chars(&link.note, 86),
            ));
        }
    }
    y += 36.0;
    let height = y.max(120.0);
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"760\" height=\"{height:.0}\" viewBox=\"0 0 760 {height:.0}\">\n\
         <rect width=\"760\" height=\"{height:.0}\" fill=\"#14120f\"/>\n\
         <rect width=\"760\" height=\"8\" fill=\"#e25b2a\"/>\n\
         {}\n</svg>\n",
        parts.join("\n")
    )
}

fn svg_text(x: f32, y: f32, size: u8, fill: &str, heavy: bool, text: &str) -> String {
    let weight = if heavy { " font-weight=\"700\"" } else { "" };
    format!(
        "<text x=\"{x:.0}\" y=\"{y:.0}\" fill=\"{fill}\" font-size=\"{size}\" font-family=\"sans-serif\"{weight}>{}</text>",
        xml_escape(text)
    )
}

fn wrap_lines(input: &str, max_chars: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in input.split_whitespace() {
        let next = if line.is_empty() {
            word.len()
        } else {
            line.len() + 1 + word.len()
        };
        if next > max_chars && !line.is_empty() {
            lines.push(std::mem::take(&mut line));
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(word);
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

impl Storage {
    pub fn create_research_project(&self, title: &str) -> Result<i64> {
        let title = title.trim();
        if title.is_empty() {
            bail!("project title is empty");
        }
        let title = truncate_chars(title, 120);
        let now = Utc::now().to_rfc3339();
        self.conn.execute(
            "INSERT INTO research_projects (title, summary, created_at, updated_at) VALUES (?1, '', ?2, ?2)",
            params![title, now],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn list_research_projects(&self) -> Result<Vec<ResearchProject>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, title, updated_at FROM research_projects ORDER BY updated_at DESC, id DESC",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(ResearchProject {
                id: row.get(0)?,
                title: row.get(1)?,
                updated_at: row.get(2)?,
            })
        })?;
        let mut projects = Vec::new();
        for row in rows {
            projects.push(row?);
        }
        Ok(projects)
    }

    pub fn delete_research_project(&self, project_id: i64) -> Result<()> {
        self.conn.execute(
            "DELETE FROM research_projects WHERE id = ?1",
            params![project_id],
        )?;
        Ok(())
    }

    pub fn add_research_seeds(
        &self,
        project_id: i64,
        article_id: Option<i64>,
        seeds: &[SubjectSeed],
    ) -> Result<usize> {
        let mut added = 0usize;
        for seed in seeds {
            let norm = normalize_subject(&seed.norm);
            if norm.is_empty() {
                continue;
            }
            let subject_id = self.upsert_subject(&norm, &seed.display, &seed.kind)?;
            let inserted = self.conn.execute(
                "INSERT OR IGNORE INTO project_subjects (project_id, subject_id, note) VALUES (?1, ?2, '')",
                params![project_id, subject_id],
            )?;
            added += inserted;
            if let Some(article_id) = article_id {
                self.conn.execute(
                    "INSERT OR REPLACE INTO article_research (article_id, subject_id, span) VALUES (?1, ?2, ?3)",
                    params![article_id, subject_id, seed.span],
                )?;
            }
        }
        self.touch_project(project_id)?;
        Ok(added)
    }

    pub fn import_article_subjects(&self, project_id: i64, article_id: i64) -> Result<usize> {
        let Some((title, summary, content_text, full)) = self
            .conn
            .query_row(
                "SELECT title, summary, content_text, full_content_text FROM articles WHERE id = ?1",
                params![article_id],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, Option<String>>(3)?,
                    ))
                },
            )
            .optional()?
        else {
            bail!("article {article_id} was not found");
        };
        let body = article_body(&summary, &content_text, full.as_deref());
        let seeds = subjects_from_article(&title, &body);
        self.add_research_seeds(project_id, Some(article_id), &seeds)
    }

    pub fn load_research_project(&self, project_id: i64) -> Result<ProjectView> {
        Ok(ProjectView {
            subjects: self.list_project_subjects(project_id)?,
            edges: self.list_project_edges(project_id)?,
            records: self.list_project_records(project_id)?,
            draft: self.latest_project_draft(project_id)?,
            summary: self.project_summary(project_id)?,
        })
    }

    pub fn project_summary(&self, project_id: i64) -> Result<String> {
        self.conn
            .query_row(
                "SELECT summary FROM research_projects WHERE id = ?1",
                params![project_id],
                |row| row.get(0),
            )
            .optional()?
            .ok_or_else(|| anyhow!("research project {project_id} was not found"))
    }

    pub fn set_project_summary(&self, project_id: i64, summary: &str) -> Result<()> {
        let summary = truncate_chars(summary.trim(), SUMMARY_CHARS);
        let changed = self.conn.execute(
            "UPDATE research_projects SET summary = ?1, updated_at = ?2 WHERE id = ?3",
            params![summary, Utc::now().to_rfc3339(), project_id],
        )?;
        if changed == 0 {
            bail!("research project {project_id} was not found");
        }
        Ok(())
    }

    pub fn load_research_post(&self, article_id: i64, body_chars: usize) -> Result<ResearchPost> {
        let Some((id, title, url, summary, content_text, full, feed_title)) = self
            .conn
            .query_row(
                "SELECT a.id, a.title, a.url, a.summary, a.content_text, a.full_content_text, COALESCE(f.title, '')
                 FROM articles a
                 LEFT JOIN feeds f ON f.id = a.feed_id
                 WHERE a.id = ?1",
                params![article_id],
                |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                        row.get::<_, String>(4)?,
                        row.get::<_, Option<String>>(5)?,
                        row.get::<_, String>(6)?,
                    ))
                },
            )
            .optional()?
        else {
            bail!("article {article_id} was not found");
        };
        let body = truncate_chars(
            &article_body(&summary, &content_text, full.as_deref()),
            body_chars,
        );
        Ok(ResearchPost {
            id,
            title,
            url,
            feed_title,
            body,
        })
    }

    pub fn load_related_research_posts(&self, article_id: i64, limit: usize) -> Result<Vec<ResearchPost>> {
        let hits = self.find_related_articles(article_id, limit)?;
        let mut posts = Vec::new();
        for hit in hits {
            if hit.article_id == article_id || posts.len() == limit {
                continue;
            }
            if let Ok(post) = self.load_research_post(hit.article_id, RELATED_BODY_CHARS) {
                posts.push(post);
            }
        }
        Ok(posts)
    }

    pub fn prepare_research_prompt(&self, project_id: i64, article_id: i64) -> Result<PreparedBreakdown> {
        let source = self.load_research_post(article_id, SOURCE_BODY_CHARS)?;
        let related = self.load_related_research_posts(article_id, RELATED_POST_LIMIT)?;
        let existing: Vec<(String, String)> = self
            .list_project_subjects(project_id)?
            .into_iter()
            .map(|subject| (subject.display, subject.kind))
            .collect();
        let summary = self.project_summary(project_id)?;
        let source_url = stable_article_url(&source.url, source.id);
        let allowed_ids = related.iter().map(|post| post.id).collect();
        let prompt = research_breakdown_prompt(&source, &related, &existing, &summary);
        Ok(PreparedBreakdown {
            prompt,
            allowed_ids,
            source_url,
            related,
        })
    }

    /// Adds the model's topics, context, related-post notes, and links.
    /// Subjects and links already in the project stay.
    pub fn apply_research_breakdown(
        &self,
        project_id: i64,
        article_id: i64,
        source_url: &str,
        related: &[ResearchPost],
        breakdown: &ResearchBreakdown,
    ) -> Result<()> {
        let source_url = stable_article_url(source_url, article_id);
        let seeds: Vec<SubjectSeed> = breakdown
            .topics
            .iter()
            .filter_map(|topic| {
                let display = truncate_chars(topic.name.trim(), 120);
                let norm = normalize_subject(&display);
                if norm.is_empty() {
                    return None;
                }
                Some(SubjectSeed {
                    norm,
                    display,
                    kind: topic.kind.clone(),
                    span: truncate_chars(&topic.context, CONTEXT_CHARS),
                })
            })
            .collect();
        self.add_research_seeds(project_id, Some(article_id), &seeds)?;
        let subjects = self.list_project_subjects(project_id)?;
        let now = Utc::now().to_rfc3339();
        let related_by_id: HashMap<i64, &ResearchPost> =
            related.iter().map(|post| (post.id, post)).collect();
        for topic in &breakdown.topics {
            let norm = normalize_subject(&topic.name);
            let Some(subject) = subjects.iter().find(|item| item.norm == norm) else {
                continue;
            };
            if !topic.context.trim().is_empty() {
                self.upsert_record(
                    subject.id,
                    ORIGIN_READING,
                    "This post",
                    &source_url,
                    &truncate_chars(topic.context.trim(), CONTEXT_CHARS),
                    &now,
                    Some(article_id),
                )?;
            }
            for item in &topic.related {
                let Some(post) = related_by_id.get(&item.article_id) else {
                    continue;
                };
                let url = stable_article_url(&post.url, post.id);
                let title = if post.title.trim().is_empty() {
                    "Related post".to_string()
                } else {
                    truncate_chars(post.title.trim(), 180)
                };
                self.upsert_record(
                    subject.id,
                    ORIGIN_RELATED,
                    &title,
                    &url,
                    &truncate_chars(item.note.trim(), RELATED_NOTE_CHARS),
                    &now,
                    Some(post.id),
                )?;
            }
        }
        for link in &breakdown.links {
            let from_norm = normalize_subject(&link.from);
            let to_norm = normalize_subject(&link.to);
            let Some(from) = subjects.iter().find(|item| item.norm == from_norm) else {
                continue;
            };
            let Some(to) = subjects.iter().find(|item| item.norm == to_norm) else {
                continue;
            };
            let _ = self.add_project_edge(project_id, from.id, to.id, &link.relation);
        }
        self.set_project_summary(project_id, &breakdown.summary)?;
        Ok(())
    }

    /// Builds a web-research prompt for every topic, or for one topic and the topics linked to it.
    pub fn prepare_topic_research(
        &self,
        project_id: i64,
        focus_subject_id: Option<i64>,
    ) -> Result<TopicResearchRequest> {
        let title: String = self
            .conn
            .query_row(
                "SELECT title FROM research_projects WHERE id = ?1",
                params![project_id],
                |row| row.get(0),
            )
            .optional()?
            .ok_or_else(|| anyhow!("research project {project_id} was not found"))?;
        let all = self.list_project_subjects(project_id)?;
        let edges = self.list_project_edges(project_id)?;
        let records = self.list_project_records(project_id)?;
        let subjects: Vec<ResearchSubject> = if let Some(focus) = focus_subject_id {
            if !all.iter().any(|subject| subject.id == focus) {
                bail!("that topic is not in this project");
            }
            let mut ids = HashSet::new();
            ids.insert(focus);
            for edge in &edges {
                if edge.from_subject_id == focus || edge.to_subject_id == focus {
                    ids.insert(edge.from_subject_id);
                    ids.insert(edge.to_subject_id);
                }
            }
            all.into_iter()
                .filter(|subject| ids.contains(&subject.id))
                .collect()
        } else {
            all
        };
        if subjects.is_empty() {
            bail!("this project has no topics to research");
        }
        let ids: HashSet<i64> = subjects.iter().map(|subject| subject.id).collect();
        let kept_edges: Vec<ProjectEdge> = edges
            .into_iter()
            .filter(|edge| {
                ids.contains(&edge.from_subject_id) && ids.contains(&edge.to_subject_id)
            })
            .collect();
        let topic_lines: Vec<(String, String)> = subjects
            .iter()
            .map(|subject| {
                (
                    subject.display.clone(),
                    truncate_chars(subject.note.trim(), CONTEXT_CHARS),
                )
            })
            .collect();
        let link_lines: Vec<(String, String, String, String)> = kept_edges
            .iter()
            .map(|edge| {
                (
                    edge.from_display.clone(),
                    edge.relation.clone(),
                    edge.to_display.clone(),
                    truncate_chars(edge.note.trim(), RELATED_NOTE_CHARS),
                )
            })
            .collect();
        let mut quotes = Vec::new();
        for origin in [ORIGIN_READING, ORIGIN_WEB] {
            for record in records.iter().filter(|record| {
                ids.contains(&record.subject_id)
                    && record.origin == origin
                    && !is_stored_link_quote(&record.quote)
            }) {
                if quotes.len() == 24 {
                    break;
                }
                let display = subjects
                    .iter()
                    .find(|subject| subject.id == record.subject_id)
                    .map(|subject| subject.display.clone())
                    .unwrap_or_default();
                quotes.push((
                    display,
                    truncate_chars(record.quote.trim(), RELATED_NOTE_CHARS),
                    record.source_url.clone(),
                ));
            }
        }
        let topics: Vec<String> = subjects
            .iter()
            .map(|subject| subject.display.clone())
            .collect();
        let links: Vec<(String, String, String)> = kept_edges
            .iter()
            .map(|edge| {
                (
                    edge.from_display.clone(),
                    edge.relation.clone(),
                    edge.to_display.clone(),
                )
            })
            .collect();
        let prompt = research_topics_prompt(&title, &topic_lines, &link_lines, &quotes);
        Ok(TopicResearchRequest {
            prompt,
            topics,
            links,
        })
    }

    /// Stores web context on the topics, citations as web records, and notes on existing links.
    /// Does not add or remove topics, links, or quotes that came from a post.
    pub fn apply_topic_research(&self, project_id: i64, research: &TopicResearch) -> Result<()> {
        self.apply_topic_research_scoped(project_id, research, true)
    }

    pub fn apply_topic_research_scoped(
        &self,
        project_id: i64,
        research: &TopicResearch,
        update_project_summary: bool,
    ) -> Result<()> {
        let tx = rusqlite::Transaction::new_unchecked(
            &self.conn,
            rusqlite::TransactionBehavior::Immediate,
        )?;
        let subjects = self.list_project_subjects(project_id)?;
        let now = Utc::now().to_rfc3339();
        for finding in &research.findings {
            let norm = normalize_subject(&finding.topic);
            let Some(subject) = subjects.iter().find(|item| item.norm == norm) else {
                continue;
            };
            if !finding.context.trim().is_empty() {
                self.conn.execute(
                    "UPDATE project_subjects SET note = ?1 WHERE project_id = ?2 AND subject_id = ?3",
                    params![finding.context, project_id, subject.id],
                )?;
            }
            for source in &finding.sources {
                self.upsert_record(
                    subject.id,
                    ORIGIN_WEB,
                    &source.title,
                    &source.url,
                    &source.quote,
                    &now,
                    None,
                )?;
            }
        }
        for link in &research.links {
            let from_norm = normalize_subject(&link.from);
            let to_norm = normalize_subject(&link.to);
            let Some(from) = subjects.iter().find(|item| item.norm == from_norm) else {
                continue;
            };
            let Some(to) = subjects.iter().find(|item| item.norm == to_norm) else {
                continue;
            };
            self.conn.execute(
                "UPDATE project_edges SET note = ?1
                 WHERE project_id = ?2 AND from_subject_id = ?3 AND to_subject_id = ?4 AND relation = ?5",
                params![link.note, project_id, from.id, to.id, link.relation],
            )?;
        }
        if update_project_summary && !research.summary.trim().is_empty() {
            self.set_project_summary(project_id, &research.summary)?;
        }
        self.touch_project(project_id)?;
        tx.commit()?;
        Ok(())
    }

    pub fn list_project_subjects(&self, project_id: i64) -> Result<Vec<ResearchSubject>> {
        let mut stmt = self.conn.prepare(
            "SELECT s.id, s.norm, s.display, s.kind, ps.note
             FROM project_subjects ps
             JOIN research_subjects s ON s.id = ps.subject_id
             WHERE ps.project_id = ?1
             ORDER BY s.display COLLATE NOCASE",
        )?;
        let rows = stmt.query_map(params![project_id], |row| {
            Ok(ResearchSubject {
                id: row.get(0)?,
                norm: row.get(1)?,
                display: row.get(2)?,
                kind: row.get(3)?,
                note: row.get(4)?,
            })
        })?;
        let mut subjects = Vec::new();
        for row in rows {
            subjects.push(row?);
        }
        Ok(subjects)
    }

    pub fn add_project_edge(
        &self,
        project_id: i64,
        from_subject_id: i64,
        to_subject_id: i64,
        relation: &str,
    ) -> Result<i64> {
        let Some(relation) = normalize_relation(relation) else {
            bail!("unknown research relation");
        };
        if from_subject_id == to_subject_id {
            bail!("a subject cannot link to itself");
        }
        let members = self.list_project_subjects(project_id)?;
        if !members.iter().any(|subject| subject.id == from_subject_id)
            || !members.iter().any(|subject| subject.id == to_subject_id)
        {
            bail!("both subjects must belong to the project");
        }
        self.conn.execute(
            "INSERT OR IGNORE INTO project_edges
             (project_id, from_subject_id, to_subject_id, relation, note)
             VALUES (?1, ?2, ?3, ?4, '')",
            params![project_id, from_subject_id, to_subject_id, relation],
        )?;
        self.touch_project(project_id)?;
        let id: i64 = self.conn.query_row(
            "SELECT id FROM project_edges
             WHERE project_id = ?1 AND from_subject_id = ?2 AND to_subject_id = ?3 AND relation = ?4",
            params![project_id, from_subject_id, to_subject_id, relation],
            |row| row.get(0),
        )?;
        Ok(id)
    }

    pub fn delete_project_edge(&self, edge_id: i64) -> Result<()> {
        self.conn
            .execute("DELETE FROM project_edges WHERE id = ?1", params![edge_id])?;
        Ok(())
    }

    pub fn remove_project_subject(&self, project_id: i64, subject_id: i64) -> Result<()> {
        self.conn.execute(
            "DELETE FROM project_edges
             WHERE project_id = ?1 AND (from_subject_id = ?2 OR to_subject_id = ?2)",
            params![project_id, subject_id],
        )?;
        self.conn.execute(
            "DELETE FROM project_subjects WHERE project_id = ?1 AND subject_id = ?2",
            params![project_id, subject_id],
        )?;
        self.touch_project(project_id)?;
        Ok(())
    }

    pub fn list_project_edges(&self, project_id: i64) -> Result<Vec<ProjectEdge>> {
        let mut stmt = self.conn.prepare(
            "SELECT e.id, e.from_subject_id, e.to_subject_id, e.relation, sf.display, st.display, e.note
             FROM project_edges e
             JOIN research_subjects sf ON sf.id = e.from_subject_id
             JOIN research_subjects st ON st.id = e.to_subject_id
             WHERE e.project_id = ?1
             ORDER BY e.id",
        )?;
        let rows = stmt.query_map(params![project_id], |row| {
            Ok(ProjectEdge {
                id: row.get(0)?,
                from_subject_id: row.get(1)?,
                to_subject_id: row.get(2)?,
                relation: row.get(3)?,
                from_display: row.get(4)?,
                to_display: row.get(5)?,
                note: row.get(6)?,
            })
        })?;
        let mut edges = Vec::new();
        for row in rows {
            edges.push(row?);
        }
        Ok(edges)
    }

    pub fn save_reference_links(&self, project_id: i64) -> Result<usize> {
        let subjects = self.list_project_subjects(project_id)?;
        let mut saved = 0usize;
        let now = Utc::now().to_rfc3339();
        for subject in &subjects {
            for link in reference_links(&subject.kind, &subject.display) {
                let quote = format!(
                    "{STORED_LINK_PREFIX}{} for {}.",
                    link.source_title, subject.display
                );
                // Ignore an existing row so a fetched extract is not replaced by the link.
                saved += self.conn.execute(
                    "INSERT OR IGNORE INTO research_records
                     (subject_id, origin, source_title, source_url, quote, retrieved_at, article_id)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, NULL)",
                    params![
                        subject.id,
                        link.origin,
                        link.source_title,
                        link.source_url,
                        quote,
                        now
                    ],
                )?;
            }
        }
        self.touch_project(project_id)?;
        Ok(saved)
    }

    pub fn wikipedia_record(&self, subject_id: i64) -> Result<Option<ResearchRecord>> {
        self.conn
            .query_row(
                "SELECT id, subject_id, origin, source_title, source_url, quote, retrieved_at, article_id
                 FROM research_records
                 WHERE subject_id = ?1 AND source_title = 'Wikipedia' AND quote NOT LIKE 'Stored link:%'
                 ORDER BY retrieved_at DESC LIMIT 1",
                params![subject_id],
                map_record,
            )
            .optional()
            .map_err(Into::into)
    }

    pub fn save_wikipedia_record(&self, subject_id: i64, summary: &WikiSummary) -> Result<()> {
        let now = Utc::now().to_rfc3339();
        self.upsert_record(
            subject_id,
            "reference",
            "Wikipedia",
            &summary.page_url,
            &summary.extract,
            &now,
            None,
        )?;
        Ok(())
    }

    pub fn list_project_records(&self, project_id: i64) -> Result<Vec<ResearchRecord>> {
        let mut stmt = self.conn.prepare(
            "SELECT r.id, r.subject_id, r.origin, r.source_title, r.source_url, r.quote, r.retrieved_at, r.article_id
             FROM research_records r
             JOIN project_subjects ps ON ps.subject_id = r.subject_id
             WHERE ps.project_id = ?1
             ORDER BY r.retrieved_at DESC, r.id DESC",
        )?;
        let rows = stmt.query_map(params![project_id], map_record)?;
        let mut records = Vec::new();
        for row in rows {
            records.push(row?);
        }
        Ok(records)
    }

    /// Clips a highlighted reader paragraph or quote into a Research Project as an attributed record.
    pub fn clip_quote_to_research(
        &self,
        project_id: i64,
        article_id: i64,
        article_title: &str,
        feed_title: &str,
        article_url: &str,
        quote: &str,
    ) -> Result<i64> {
        let cleaned = quote.split_whitespace().collect::<Vec<_>>().join(" ");
        if cleaned.is_empty() {
            bail!("cannot clip an empty quote");
        }
        let subject_display = if article_title.trim().is_empty() {
            feed_title.trim().to_string()
        } else {
            let mut s: String = article_title.trim().chars().take(72).collect();
            if article_title.trim().chars().count() > 72 {
                s.push('…');
            }
            s
        };
        let norm = normalize_subject(&subject_display);
        let norm = if norm.is_empty() {
            format!("article-{article_id}")
        } else {
            norm
        };
        let subject_id = self.upsert_subject(&norm, &subject_display, "concept")?;
        self.conn.execute(
            "INSERT OR IGNORE INTO project_subjects (project_id, subject_id, note) VALUES (?1, ?2, '')",
            params![project_id, subject_id],
        )?;
        self.conn.execute(
            "INSERT OR REPLACE INTO article_research (article_id, subject_id, span) VALUES (?1, ?2, ?3)",
            params![
                article_id,
                subject_id,
                cleaned.chars().take(240).collect::<String>()
            ],
        )?;

        let mut hash: u64 = 0xcbf29ce484222325;
        for b in cleaned.as_bytes() {
            hash ^= u64::from(*b);
            hash = hash.wrapping_mul(0x100000001b3);
        }
        let base_url = if article_url.trim().is_empty() {
            format!("omafeeds://article/{article_id}")
        } else {
            article_url.trim().to_string()
        };
        let clip_url = format!("{base_url}#clip-{hash:016x}");
        let source_title = if feed_title.trim().is_empty() {
            article_title.trim().to_string()
        } else {
            format!("{} — {}", feed_title.trim(), article_title.trim())
        };
        self.upsert_record(
            subject_id,
            "clip",
            &source_title,
            &clip_url,
            &cleaned,
            &Utc::now().to_rfc3339(),
            Some(article_id),
        )?;
        self.touch_project(project_id)?;
        Ok(subject_id)
    }

    /// Videos from posts already linked into the project, then video pages stored as web sources.
    pub fn list_project_clips(&self, project_id: i64) -> Result<Vec<ResearchClip>> {
        let records = self.list_project_records(project_id)?;
        let mut article_ids = Vec::new();
        for record in &records {
            if let Some(article_id) = record.article_id
                && !article_ids.contains(&article_id)
            {
                article_ids.push(article_id);
            }
        }
        let mut clips = Vec::new();
        let mut seen = HashSet::new();
        for article_id in article_ids {
            if clips.len() == CLIP_CAP {
                break;
            }
            let Some(article) = self.get_article_by_id(article_id)? else {
                continue;
            };
            let context = if article.title.trim().is_empty() {
                "This post".to_string()
            } else {
                article.title.clone()
            };
            for clip in clips_in_article(
                &context,
                article.effective_content_html(),
                article.effective_content_text(),
                &article.url,
            ) {
                if clips.len() == CLIP_CAP {
                    break;
                }
                if seen.insert(clip.url.clone()) {
                    clips.push(clip);
                }
            }
        }
        for record in &records {
            if clips.len() == CLIP_CAP {
                break;
            }
            if record.origin != ORIGIN_WEB {
                continue;
            }
            let Some(detected) =
                detect_video_url(&record.source_url, Some(record.source_title.clone()), None)
            else {
                continue;
            };
            if !seen.insert(detected.url.clone()) {
                continue;
            }
            let title = detected
                .title
                .filter(|item| !item.trim().is_empty())
                .unwrap_or_else(|| record.source_title.clone());
            clips.push(ResearchClip {
                url: detected.url,
                thumbnail_url: detected.thumbnail_url,
                title,
                provider: detected.provider,
                context: "From the web".into(),
            });
        }
        Ok(clips)
    }

    pub fn save_project_draft(&self, project_id: i64, body: &str, agent_name: &str) -> Result<i64> {
        let now = Utc::now().to_rfc3339();
        self.conn.execute(
            "INSERT INTO project_drafts (project_id, body, agent_name, created_at) VALUES (?1, ?2, ?3, ?4)",
            params![project_id, body, agent_name, now],
        )?;
        self.touch_project(project_id)?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn latest_project_draft(&self, project_id: i64) -> Result<Option<ProjectDraft>> {
        self.conn
            .query_row(
                "SELECT body, agent_name, created_at FROM project_drafts
                 WHERE project_id = ?1 ORDER BY id DESC LIMIT 1",
                params![project_id],
                |row| {
                    Ok(ProjectDraft {
                        body: row.get(0)?,
                        agent_name: row.get(1)?,
                        created_at: row.get(2)?,
                    })
                },
            )
            .optional()
            .map_err(Into::into)
    }

    fn upsert_subject(&self, norm: &str, display: &str, kind: &str) -> Result<i64> {
        let now = Utc::now().to_rfc3339();
        self.conn.execute(
            "INSERT OR IGNORE INTO research_subjects (norm, display, kind, created_at) VALUES (?1, ?2, ?3, ?4)",
            params![norm, display.trim(), kind, now],
        )?;
        let id: i64 = self.conn.query_row(
            "SELECT id FROM research_subjects WHERE norm = ?1",
            params![norm],
            |row| row.get(0),
        )?;
        Ok(id)
    }

    #[allow(clippy::too_many_arguments)]
    fn upsert_record(
        &self,
        subject_id: i64,
        origin: &str,
        source_title: &str,
        source_url: &str,
        quote: &str,
        retrieved_at: &str,
        article_id: Option<i64>,
    ) -> Result<usize> {
        let changed = self.conn.execute(
            "INSERT INTO research_records
             (subject_id, origin, source_title, source_url, quote, retrieved_at, article_id)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(subject_id, source_url) DO UPDATE SET
               origin = excluded.origin,
               source_title = excluded.source_title,
               quote = excluded.quote,
               retrieved_at = excluded.retrieved_at,
               article_id = COALESCE(excluded.article_id, research_records.article_id)",
            params![
                subject_id,
                origin,
                source_title,
                source_url,
                quote,
                retrieved_at,
                article_id
            ],
        )?;
        Ok(changed)
    }

    fn touch_project(&self, project_id: i64) -> Result<()> {
        self.conn.execute(
            "UPDATE research_projects SET updated_at = ?1 WHERE id = ?2",
            params![Utc::now().to_rfc3339(), project_id],
        )?;
        Ok(())
    }
}

fn article_body(summary: &str, content_text: &str, full: Option<&str>) -> String {
    if let Some(full) = full
        && full.chars().count() > 80
    {
        return full.to_string();
    }
    format!("{summary}\n{content_text}")
}

fn map_record(row: &rusqlite::Row<'_>) -> rusqlite::Result<ResearchRecord> {
    Ok(ResearchRecord {
        id: row.get(0)?,
        subject_id: row.get(1)?,
        origin: row.get(2)?,
        source_title: row.get(3)?,
        source_url: row.get(4)?,
        quote: row.get(5)?,
        retrieved_at: row.get(6)?,
        article_id: row.get(7)?,
    })
}

fn stable_article_url(url: &str, article_id: i64) -> String {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        format!("omafeeds://article/{article_id}")
    } else {
        trimmed.to_string()
    }
}
