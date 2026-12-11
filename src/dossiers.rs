use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow};
use chrono::{DateTime, Utc};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::agent::run_agent_prompt_with_schema;
use crate::config::UserSettings;
use crate::models::Article;
use crate::storage::Storage;

const MAX_SYNTHESIS_ARTICLES: usize = 12;
const MAX_ARTICLE_CHARS: usize = 2_000;
const MAX_NOTES_CHARS: usize = 4_000;

const DOSSIER_MEMO_JSON_SCHEMA: &str = r#"{"type":"object","properties":{"thesis":{"type":"string"},"findings":{"type":"array","items":{"type":"object","properties":{"claim":{"type":"string"},"article_ids":{"type":"array","items":{"type":"integer"}}},"required":["claim","article_ids"],"additionalProperties":false}},"tensions":{"type":"array","items":{"type":"string"}},"open_questions":{"type":"array","items":{"type":"string"}}},"required":["thesis","findings","tensions","open_questions"],"additionalProperties":false}"#;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DossierMemo {
    #[serde(default)]
    pub thesis: String,
    #[serde(default)]
    pub findings: Vec<DossierFinding>,
    #[serde(default)]
    pub tensions: Vec<String>,
    #[serde(default)]
    pub open_questions: Vec<String>,
    #[serde(default)]
    pub agent_name: String,
    pub generated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DossierFinding {
    pub claim: String,
    #[serde(default)]
    pub article_ids: Vec<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dossier {
    pub id: i64,
    pub name: String,
    pub notes: String,
    pub memo: Option<DossierMemo>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub pin_count: usize,
}

#[derive(Debug, Clone)]
pub struct DossierPin {
    pub article_id: i64,
    pub annotation: String,
    pub pinned_at: DateTime<Utc>,
    pub article: Option<Article>,
}

#[derive(Debug, Deserialize)]
struct RawMemo {
    #[serde(default)]
    thesis: String,
    #[serde(default)]
    findings: Vec<RawFinding>,
    #[serde(default)]
    tensions: Vec<String>,
    #[serde(default)]
    open_questions: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct RawFinding {
    #[serde(default)]
    claim: String,
    #[serde(default)]
    article_ids: Vec<i64>,
}

impl Storage {
    pub fn list_dossiers(&self) -> Result<Vec<Dossier>> {
        let mut stmt = self.conn().prepare(
            "SELECT d.id, d.name, d.notes, d.synthesis_json, d.created_at, d.updated_at,
                    (SELECT COUNT(*) FROM dossier_items i WHERE i.dossier_id = d.id)
             FROM dossiers d
             ORDER BY d.updated_at DESC, d.id DESC",
        )?;
        let rows = stmt.query_map([], map_dossier_row)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn get_dossier(&self, id: i64) -> Result<Option<Dossier>> {
        let mut stmt = self.conn().prepare(
            "SELECT d.id, d.name, d.notes, d.synthesis_json, d.created_at, d.updated_at,
                    (SELECT COUNT(*) FROM dossier_items i WHERE i.dossier_id = d.id)
             FROM dossiers d
             WHERE d.id = ?1",
        )?;
        stmt.query_row(params![id], map_dossier_row)
            .optional()
            .context("loading dossier")
    }

    pub fn create_dossier(&self, name: &str) -> Result<Dossier> {
        let name = clean_name(name);
        let now = Utc::now().to_rfc3339();
        self.conn().execute(
            "INSERT INTO dossiers (name, notes, created_at, updated_at) VALUES (?1, '', ?2, ?2)",
            params![name, now],
        )?;
        let id = self.conn().last_insert_rowid();
        self.get_dossier(id)?
            .context("created dossier was not readable")
    }

    pub fn rename_dossier(&self, id: i64, name: &str) -> Result<()> {
        let name = clean_name(name);
        self.conn().execute(
            "UPDATE dossiers SET name = ?1, updated_at = ?2 WHERE id = ?3",
            params![name, Utc::now().to_rfc3339(), id],
        )?;
        Ok(())
    }

    pub fn set_dossier_notes(&self, id: i64, notes: &str) -> Result<()> {
        self.conn().execute(
            "UPDATE dossiers SET notes = ?1, updated_at = ?2 WHERE id = ?3",
            params![notes, Utc::now().to_rfc3339(), id],
        )?;
        Ok(())
    }

    pub fn delete_dossier(&self, id: i64) -> Result<()> {
        self.conn()
            .execute("DELETE FROM dossiers WHERE id = ?1", params![id])?;
        Ok(())
    }

    /// Returns `true` when a new pin row was inserted.
    /// A repeat pin leaves `pinned_at` and the annotation untouched.
    pub fn pin_article(&self, dossier_id: i64, article_id: i64) -> Result<bool> {
        let inserted = self.conn().execute(
            "INSERT OR IGNORE INTO dossier_items (dossier_id, article_id, annotation, pinned_at)
             VALUES (?1, ?2, '', ?3)",
            params![dossier_id, article_id, Utc::now().to_rfc3339()],
        )?;
        if inserted > 0 {
            self.touch_dossier(dossier_id)?;
        }
        Ok(inserted > 0)
    }

    pub fn unpin_article(&self, dossier_id: i64, article_id: i64) -> Result<()> {
        self.conn().execute(
            "DELETE FROM dossier_items WHERE dossier_id = ?1 AND article_id = ?2",
            params![dossier_id, article_id],
        )?;
        self.touch_dossier(dossier_id)?;
        Ok(())
    }

    pub fn set_pin_annotation(
        &self,
        dossier_id: i64,
        article_id: i64,
        annotation: &str,
    ) -> Result<()> {
        self.conn().execute(
            "UPDATE dossier_items SET annotation = ?1 WHERE dossier_id = ?2 AND article_id = ?3",
            params![annotation, dossier_id, article_id],
        )?;
        Ok(())
    }

    pub fn list_pins(&self, dossier_id: i64) -> Result<Vec<DossierPin>> {
        let raw = {
            let mut stmt = self.conn().prepare(
                "SELECT article_id, annotation, pinned_at
                 FROM dossier_items
                 WHERE dossier_id = ?1
                 ORDER BY pinned_at DESC, article_id DESC",
            )?;
            let rows = stmt.query_map(params![dossier_id], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            })?;
            rows.collect::<Result<Vec<_>, _>>()?
        };
        let mut out = Vec::new();
        for (article_id, annotation, pinned_raw) in raw {
            let article = self.get_article_by_id(article_id)?;
            out.push(DossierPin {
                article_id,
                annotation,
                pinned_at: parse_time(&pinned_raw),
                article,
            });
        }
        Ok(out)
    }

    pub fn pinned_article_ids(&self) -> Result<HashSet<i64>> {
        let mut stmt = self
            .conn()
            .prepare("SELECT DISTINCT article_id FROM dossier_items")?;
        let rows = stmt.query_map([], |row| row.get::<_, i64>(0))?;
        let mut ids = HashSet::new();
        for row in rows {
            ids.insert(row?);
        }
        Ok(ids)
    }

    pub fn save_dossier_memo(&self, id: i64, memo: &DossierMemo) -> Result<()> {
        let json = serde_json::to_string(memo).context("serializing dossier memo")?;
        self.conn().execute(
            "UPDATE dossiers
             SET synthesis_json = ?1, synthesis_agent = ?2, synthesis_at = ?3, updated_at = ?3
             WHERE id = ?4",
            params![json, memo.agent_name, memo.generated_at.to_rfc3339(), id],
        )?;
        Ok(())
    }

    fn touch_dossier(&self, id: i64) -> Result<()> {
        self.conn().execute(
            "UPDATE dossiers SET updated_at = ?1 WHERE id = ?2",
            params![Utc::now().to_rfc3339(), id],
        )?;
        Ok(())
    }
}

fn map_dossier_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Dossier> {
    let synthesis_json: Option<String> = row.get(3)?;
    let memo = synthesis_json.and_then(|json| serde_json::from_str::<DossierMemo>(&json).ok());
    let pin_count: i64 = row.get(6)?;
    Ok(Dossier {
        id: row.get(0)?,
        name: row.get(1)?,
        notes: row.get(2)?,
        memo,
        created_at: parse_time(&row.get::<_, String>(4)?),
        updated_at: parse_time(&row.get::<_, String>(5)?),
        pin_count: pin_count.max(0) as usize,
    })
}

fn parse_time(raw: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(raw)
        .map(|dt| dt.with_timezone(&Utc))
        .unwrap_or_else(|_| Utc::now())
}

fn clean_name(name: &str) -> String {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        "Untitled Dossier".into()
    } else {
        trimmed.to_string()
    }
}

/// Builds the editor prompt for a dossier synthesis memo.
pub fn build_dossier_synthesis_prompt(name: &str, notes: &str, articles: &[Article]) -> String {
    let sample = &articles[..articles.len().min(MAX_SYNTHESIS_ARTICLES)];
    let mut items = String::new();
    for article in sample {
        let body = clip_chars(&article_body(article), MAX_ARTICLE_CHARS);
        items.push_str(&format!(
            "[id={}] {} | {} | {} | {}\nContent:\n{}\n\n",
            article.id,
            article.feed_title,
            article.published_at.format("%Y-%m-%d"),
            article.title,
            article.url,
            body
        ));
    }
    let notes = clip_chars(notes.trim(), MAX_NOTES_CHARS);
    let notes_block = if notes.is_empty() {
        "(none)".to_string()
    } else {
        notes
    };
    format!(
        "You are a research editor writing a sourced memo for the dossier \"{name}\".\n\
Do NOT run shell commands, curl, or other tools.\n\
The researcher's notes are private context. Do not treat them as citable facts.\n\
Every article_id MUST come verbatim from the [id=...] list below. Do not invent sources.\n\
Return ONLY a valid JSON object with:\n\
- `thesis`: 1-3 sentences stating what the pinned sources collectively show.\n\
- `findings`: 3 to 6 objects. Each has `claim` (one concrete sentence) and `article_ids` (the ids that support it).\n\
- `tensions`: 0 to 4 short sentences on disagreements or gaps between sources.\n\
- `open_questions`: 0 to 4 questions the sources leave unresolved.\n\n\
Researcher notes:\n{notes_block}\n\n\
Pinned sources:\n{items}"
    )
}

pub fn run_dossier_synthesis(
    settings: &UserSettings,
    name: &str,
    notes: &str,
    articles: &[Article],
) -> Result<(String, DossierMemo)> {
    if articles.is_empty() {
        return Err(anyhow!("Pin at least one article before synthesizing."));
    }
    let prompt = build_dossier_synthesis_prompt(name, notes, articles);
    let (agent_id, raw) =
        run_agent_prompt_with_schema(settings, &prompt, Some(DOSSIER_MEMO_JSON_SCHEMA))?;
    let allowed: Vec<i64> = articles.iter().map(|a| a.id).collect();
    let memo = parse_dossier_memo(&raw, &allowed, &agent_id)?;
    Ok((agent_id, memo))
}

/// Parses a structured dossier memo from raw JSON, a fenced block, or a Grok JSON envelope.
/// Article ids that are not in `allowed_ids` are dropped.
pub fn parse_dossier_memo(raw: &str, allowed_ids: &[i64], agent_name: &str) -> Result<DossierMemo> {
    let parsed = extract_raw_memo(raw)?;
    let allowed: HashSet<i64> = allowed_ids.iter().copied().collect();
    let findings = parsed
        .findings
        .into_iter()
        .filter_map(|finding| {
            let claim = finding.claim.trim().to_string();
            if claim.is_empty() {
                return None;
            }
            let mut article_ids = Vec::new();
            for id in finding.article_ids {
                if allowed.contains(&id) && !article_ids.contains(&id) {
                    article_ids.push(id);
                }
            }
            if article_ids.is_empty() {
                return None;
            }
            Some(DossierFinding { claim, article_ids })
        })
        .collect::<Vec<_>>();
    let thesis = parsed.thesis.trim().to_string();
    if thesis.is_empty() && findings.is_empty() {
        return Err(anyhow!(
            "Dossier synthesis response did not contain a thesis or any cited findings"
        ));
    }
    let clean = |items: Vec<String>| {
        items
            .into_iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
    };
    Ok(DossierMemo {
        thesis,
        findings,
        tensions: clean(parsed.tensions),
        open_questions: clean(parsed.open_questions),
        agent_name: agent_name.to_string(),
        generated_at: Utc::now(),
    })
}

fn extract_raw_memo(raw: &str) -> Result<RawMemo> {
    let stripped = strip_fence(raw.trim());
    if let Ok(value) = serde_json::from_str::<serde_json::Value>(stripped)
        && let Some(memo) = memo_from_value(&value)?
    {
        return Ok(memo);
    }
    if let Some(slice) = extract_json_object(stripped)
        && let Ok(value) = serde_json::from_str::<serde_json::Value>(slice)
        && let Some(memo) = memo_from_value(&value)?
    {
        return Ok(memo);
    }
    Err(anyhow!(
        "Agent response did not contain a valid structured dossier memo"
    ))
}

fn memo_from_value(value: &serde_json::Value) -> Result<Option<RawMemo>> {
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
            if map.contains_key("thesis") || map.contains_key("findings") {
                let memo: RawMemo =
                    serde_json::from_value(value.clone()).context("parsing dossier memo JSON")?;
                return Ok(Some(memo));
            }
            for key in ["structured_output", "structuredOutput"] {
                if let Some(inner) = map.get(key)
                    && !inner.is_null()
                    && let Some(memo) = memo_from_value(inner)?
                {
                    return Ok(Some(memo));
                }
            }
            for key in ["result", "text"] {
                if let Some(text) = map.get(key).and_then(|v| v.as_str())
                    && !text.trim().is_empty()
                    && let Ok(memo) = extract_raw_memo(text)
                {
                    return Ok(Some(memo));
                }
            }
            Ok(None)
        }
        serde_json::Value::String(text) => {
            if text.trim().is_empty() {
                return Ok(None);
            }
            match extract_raw_memo(text) {
                Ok(memo) => Ok(Some(memo)),
                Err(_) => Ok(None),
            }
        }
        _ => Ok(None),
    }
}

fn strip_fence(raw: &str) -> &str {
    let trimmed = raw.trim();
    let Some(rest) = trimmed.strip_prefix("```") else {
        return trimmed;
    };
    let rest = rest
        .strip_prefix("json")
        .or_else(|| rest.strip_prefix("JSON"))
        .unwrap_or(rest);
    let rest = rest.trim_start_matches('\n').trim();
    rest.strip_suffix("```").unwrap_or(rest).trim()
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

fn article_body(article: &Article) -> String {
    let text = article.effective_content_text().trim();
    if !text.is_empty() {
        text.to_string()
    } else {
        article.summary.trim().to_string()
    }
}

fn clip_chars(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        s.chars().take(max).collect()
    }
}

pub fn dossier_slug(name: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            dash = false;
        } else if !dash && !out.is_empty() {
            out.push('-');
            dash = true;
        }
    }
    let out = out.trim_matches('-').to_string();
    if out.is_empty() {
        "dossier".into()
    } else {
        out
    }
}

pub fn default_dossier_export_dir() -> PathBuf {
    if let Some(docs) = dirs::document_dir() {
        return docs.join("Omafeeds").join("Dossiers");
    }
    if let Some(downloads) = dirs::download_dir() {
        return downloads.join("Omafeeds").join("Dossiers");
    }
    dirs::home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("Omafeeds")
        .join("Dossiers")
}

pub fn render_dossier_markdown(dossier: &Dossier, pins: &[DossierPin]) -> String {
    let mut out = String::new();
    let title = dossier.name.replace('"', "\\\"");
    out.push_str("---\n");
    out.push_str(&format!("title: \"{title}\"\n"));
    out.push_str(&format!(
        "date: {}\n",
        dossier.updated_at.format("%Y-%m-%d")
    ));
    out.push_str("tags:\n");
    out.push_str("  - omafeeds/dossier\n");
    out.push_str("source: omafeeds\n");
    out.push_str("---\n\n");
    out.push_str(&format!("# {}\n\n", dossier.name));
    out.push_str("## Notes\n\n");
    if dossier.notes.trim().is_empty() {
        out.push_str("No notes yet.\n\n");
    } else {
        out.push_str(dossier.notes.trim());
        out.push_str("\n\n");
    }
    if let Some(memo) = &dossier.memo {
        out.push_str("## Synthesis\n\n");
        if !memo.thesis.trim().is_empty() {
            out.push_str(&format!("**Thesis.** {}\n\n", memo.thesis.trim()));
        }
        if !memo.findings.is_empty() {
            out.push_str("### Findings\n\n");
            for finding in &memo.findings {
                out.push_str("- ");
                out.push_str(&finding.claim);
                let cites = citation_links(finding, pins);
                if !cites.is_empty() {
                    out.push(' ');
                    out.push_str(&cites);
                }
                out.push('\n');
            }
            out.push('\n');
        }
        if !memo.tensions.is_empty() {
            out.push_str("### Tensions\n\n");
            for item in &memo.tensions {
                out.push_str(&format!("- {item}\n"));
            }
            out.push('\n');
        }
        if !memo.open_questions.is_empty() {
            out.push_str("### Open questions\n\n");
            for item in &memo.open_questions {
                out.push_str(&format!("- {item}\n"));
            }
            out.push('\n');
        }
    }
    out.push_str("## Sources\n\n");
    if pins.is_empty() {
        out.push_str("No pinned articles.\n");
    } else {
        for (idx, pin) in pins.iter().enumerate() {
            match &pin.article {
                Some(article) => {
                    out.push_str(&format!(
                        "{}. [{}]({}) — {} · {}\n",
                        idx + 1,
                        article.title.replace(['[', ']'], ""),
                        article.url,
                        article.feed_title,
                        article.published_at.format("%Y-%m-%d")
                    ));
                }
                None => {
                    out.push_str(&format!(
                        "{}. Unavailable article {}\n",
                        idx + 1,
                        pin.article_id
                    ));
                }
            }
            if !pin.annotation.trim().is_empty() {
                out.push_str(&format!("   Note: {}\n", pin.annotation.trim()));
            }
        }
    }
    out
}

fn citation_links(finding: &DossierFinding, pins: &[DossierPin]) -> String {
    let mut parts = Vec::new();
    for id in &finding.article_ids {
        let Some(pin) = pins.iter().find(|p| p.article_id == *id) else {
            continue;
        };
        let Some(article) = &pin.article else {
            continue;
        };
        if article.url.trim().is_empty() {
            continue;
        }
        let label = if article.feed_title.trim().is_empty() {
            article.title.clone()
        } else {
            article.feed_title.clone()
        };
        parts.push(format!("([{label}]({}))", article.url));
    }
    parts.join(" ")
}

pub fn write_dossier_markdown(dir: &Path, dossier: &Dossier, markdown: &str) -> Result<PathBuf> {
    fs::create_dir_all(dir)
        .with_context(|| format!("creating dossier export directory {}", dir.display()))?;
    let slug = dossier_slug(&dossier.name);
    let plain = dir.join(format!("{slug}.md"));
    let path = if plain.exists() {
        dir.join(format!("{slug}-{}.md", dossier.id))
    } else {
        plain
    };
    let tmp = path.with_extension("md.tmp");
    fs::write(&tmp, markdown).with_context(|| format!("writing {}", tmp.display()))?;
    fs::rename(&tmp, &path).with_context(|| format!("moving export into {}", path.display()))?;
    Ok(path)
}
