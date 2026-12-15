//! Research projects: subjects extracted from articles, links the reader draws,
//! sourced quotes, and drafts. Everything lives in the same SQLite file.

use std::fs;
use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use chrono::{DateTime, Duration, Utc};
use rusqlite::{Connection, OptionalExtension, params};

use crate::graph::extract_concepts;
use crate::storage::Storage;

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

pub fn layout_nodes(subjects: &[ResearchSubject]) -> Vec<PlacedNode> {
    let count = subjects.len();
    if count == 0 {
        return Vec::new();
    }
    let cx = GRAPH_W / 2.0;
    let cy = GRAPH_H / 2.0;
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
    let node_w = research_node_width(count);
    let radius = ((GRAPH_W - node_w) * 0.5 - 8.0)
        .min((GRAPH_H - 28.0) * 0.5 - 8.0)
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
        })
    }

    pub fn list_project_subjects(&self, project_id: i64) -> Result<Vec<ResearchSubject>> {
        let mut stmt = self.conn.prepare(
            "SELECT s.id, s.norm, s.display, s.kind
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

    pub fn list_project_edges(&self, project_id: i64) -> Result<Vec<ProjectEdge>> {
        let mut stmt = self.conn.prepare(
            "SELECT e.id, e.from_subject_id, e.to_subject_id, e.relation, sf.display, st.display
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
                "SELECT id, subject_id, origin, source_title, source_url, quote, retrieved_at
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
            "SELECT r.id, r.subject_id, r.origin, r.source_title, r.source_url, r.quote, r.retrieved_at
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
               retrieved_at = excluded.retrieved_at",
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
    })
}
