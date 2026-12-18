//! Local concept index and cross-feed related-article lookup.
//!
//! Extraction is purely lexical: no model calls. Concepts land in `article_concepts`.
//! Article text lands in the FTS5 table `articles_fts`. An `index_state` row in
//! `article_concepts` records that an article was indexed, including articles that
//! produced no concepts, so backfill does not rescan them.

use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params, params_from_iter};
use sha2::{Digest, Sha256};

const EXTRACT_CHARS: usize = 12_000;
const FTS_CHARS: usize = 16_000;
const MAX_CONCEPTS: usize = 24;
const MAX_TITLE_TOPICS: usize = 6;
const MAX_CONCEPT_DF: i64 = 120;
const STRONG_CONCEPT_WEIGHT: f64 = 2.5;
const CROSS_FEED_BOOST: f64 = 1.40;
const CROSS_CATEGORY_BOOST: f64 = 1.25;
const INDEX_STATE_KIND: &str = "index_state";

#[derive(Debug, Clone, PartialEq)]
pub struct ExtractedConcept {
    pub norm: String,
    pub display: String,
    pub kind: &'static str,
    pub weight: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RelatedArticle {
    pub article_id: i64,
    pub title: String,
    pub feed_id: i64,
    pub feed_title: String,
    pub feed_category: String,
    pub shared_concepts: Vec<String>,
    pub score: f64,
    pub cross_feed: bool,
    pub cross_category: bool,
}

struct Token {
    text: String,
    lower: String,
    sentence_start: bool,
    in_title: bool,
}

struct Accum {
    display: String,
    kind: &'static str,
    weight: f64,
}

pub fn ensure_schema(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS article_concepts (
            article_id INTEGER NOT NULL REFERENCES articles(id) ON DELETE CASCADE,
            concept    TEXT NOT NULL,
            display    TEXT NOT NULL,
            kind       TEXT NOT NULL,
            weight     REAL NOT NULL,
            PRIMARY KEY (article_id, concept)
        );

        CREATE INDEX IF NOT EXISTS idx_article_concepts_concept
            ON article_concepts(concept, article_id);

        CREATE VIRTUAL TABLE IF NOT EXISTS articles_fts USING fts5(
            title,
            body,
            tokenize = 'unicode61 remove_diacritics 2'
        );

        CREATE TRIGGER IF NOT EXISTS articles_fts_ad
        AFTER DELETE ON articles
        BEGIN
            DELETE FROM articles_fts WHERE rowid = old.id;
        END;
        ",
    )?;
    Ok(())
}

pub fn index_articles(conn: &Connection, article_ids: &[i64]) -> Result<()> {
    if article_ids.is_empty() {
        return Ok(());
    }
    let mut work = Vec::new();
    for &article_id in article_ids {
        let Some((title, summary, content_text, full_content_text)) =
            load_article_text(conn, article_id)?
        else {
            continue;
        };
        let body = indexed_body(&summary, &content_text, full_content_text.as_deref());
        let fts_body = truncate_chars(&body, FTS_CHARS);
        let extract_body = truncate_chars(&fts_body, EXTRACT_CHARS);
        let hash = source_hash(&title, &fts_body);
        if stored_hash(conn, article_id)?.as_deref() == Some(hash.as_str()) {
            continue;
        }
        let concepts = extract_concepts(&title, &extract_body);
        work.push((article_id, title, fts_body, hash, concepts));
    }
    if work.is_empty() {
        return Ok(());
    }
    let tx = rusqlite::Transaction::new_unchecked(conn, rusqlite::TransactionBehavior::Immediate)?;
    {
        let mut del_c = tx.prepare("DELETE FROM article_concepts WHERE article_id = ?1")?;
        let mut del_f = tx.prepare("DELETE FROM articles_fts WHERE rowid = ?1")?;
        let mut ins_c = tx.prepare(
            "INSERT INTO article_concepts (article_id, concept, display, kind, weight)
             VALUES (?1, ?2, ?3, ?4, ?5)",
        )?;
        let mut ins_f = tx.prepare(
            "INSERT INTO articles_fts (rowid, title, body) VALUES (?1, ?2, ?3)",
        )?;
        for (article_id, title, fts_body, hash, concepts) in &work {
            del_c.execute(params![article_id])?;
            del_f.execute(params![article_id])?;
            for concept in concepts {
                ins_c.execute(params![
                    article_id,
                    concept.norm,
                    concept.display,
                    concept.kind,
                    concept.weight
                ])?;
            }
            ins_c.execute(params![article_id, "", hash, INDEX_STATE_KIND, 0.0])?;
            ins_f.execute(params![article_id, title, fts_body])?;
        }
    }
    tx.commit()?;
    Ok(())
}

pub fn index_article(conn: &Connection, article_id: i64) -> Result<()> {
    let Some((title, summary, content_text, full_content_text)) =
        load_article_text(conn, article_id)?
    else {
        return Ok(());
    };
    let body = indexed_body(&summary, &content_text, full_content_text.as_deref());
    let fts_body = truncate_chars(&body, FTS_CHARS);
    let extract_body = truncate_chars(&fts_body, EXTRACT_CHARS);
    let hash = source_hash(&title, &fts_body);
    if stored_hash(conn, article_id)?.as_deref() == Some(hash.as_str()) {
        return Ok(());
    }
    let concepts = extract_concepts(&title, &extract_body);
    write_index(conn, article_id, &title, &fts_body, &hash, &concepts)?;
    Ok(())
}

/// Indexes articles that have never been through the concept extractor.
pub fn backfill_unindexed(conn: &Connection, limit: usize) -> Result<usize> {
    if limit == 0 {
        return Ok(0);
    }
    let mut stmt = conn.prepare(
        "SELECT a.id FROM articles a
         WHERE NOT EXISTS (
            SELECT 1 FROM article_concepts s
            WHERE s.article_id = a.id AND s.kind = 'index_state'
         )
         ORDER BY a.published_at DESC
         LIMIT ?1",
    )?;
    let mut ids = Vec::new();
    let rows = stmt.query_map(params![limit as i64], |row| row.get::<_, i64>(0))?;
    for row in rows {
        ids.push(row?);
    }
    drop(stmt);
    index_articles(conn, &ids)?;
    Ok(ids.len())
}

pub fn find_related(
    conn: &Connection,
    article_id: i64,
    limit: usize,
) -> Result<Vec<RelatedArticle>> {
    if limit == 0 {
        return Ok(Vec::new());
    }
    if !has_index_state(conn, article_id)? {
        index_article(conn, article_id)?;
    }

    let Some((source_feed, source_category)) = conn
        .query_row(
            "SELECT a.feed_id, f.category
             FROM articles a
             JOIN feeds f ON f.id = a.feed_id
             WHERE a.id = ?1",
            params![article_id],
            |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)),
        )
        .optional()?
    else {
        return Ok(Vec::new());
    };

    let mut mine_stmt = conn.prepare(
        "SELECT concept, display, weight FROM article_concepts
         WHERE article_id = ?1 AND kind != 'index_state'",
    )?;
    let mine_rows = mine_stmt.query_map(params![article_id], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, f64>(2)?,
        ))
    })?;
    let mut mine: Vec<(String, String, f64)> = Vec::new();
    for row in mine_rows {
        mine.push(row?);
    }
    drop(mine_stmt);
    if mine.is_empty() {
        return Ok(Vec::new());
    }

    let total_docs: usize = conn
        .query_row("SELECT COUNT(*) FROM articles", [], |row| row.get::<_, i64>(0))
        .unwrap_or(1)
        .max(1) as usize;
    // Scale the DF ceiling with corpus size so core topics (Rust, Linux, AI) never vanish
    // once a user accumulates months of articles, while IDF downweights overly common terms.
    let df_ceiling = MAX_CONCEPT_DF.max((total_docs / 5) as i64);
    let df = concept_document_frequencies(conn, &mine)?;
    let eligible: Vec<(String, String, f64)> = mine
        .into_iter()
        .filter(|(concept, _, _)| df.get(concept).copied().unwrap_or(0) <= df_ceiling)
        .collect();
    if eligible.is_empty() {
        return Ok(Vec::new());
    }

    let mut weight_of: HashMap<String, (String, f64, f64)> = HashMap::new();
    for (concept, display, weight) in &eligible {
        let doc_freq = df.get(concept).copied().unwrap_or(1).max(1) as f64;
        let idf = (((total_docs as f64) + 1.0) / (doc_freq + 1.0))
            .ln()
            .max(0.25);
        weight_of.insert(concept.clone(), (display.clone(), *weight, idf));
    }

    let placeholders = vec!["?"; eligible.len()].join(", ");
    let sql = format!(
        "SELECT a.id, a.title, a.feed_id, f.title, f.category, a.published_at, ac.concept, ac.weight
         FROM article_concepts ac
         JOIN articles a ON a.id = ac.article_id
         JOIN feeds f ON f.id = a.feed_id
         WHERE ac.article_id != ?1
           AND ac.kind != 'index_state'
           AND ac.concept IN ({placeholders})"
    );
    let mut bind: Vec<rusqlite::types::Value> = Vec::with_capacity(1 + eligible.len());
    bind.push(rusqlite::types::Value::Integer(article_id));
    for (concept, _, _) in &eligible {
        bind.push(rusqlite::types::Value::Text(concept.clone()));
    }

    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(params_from_iter(bind.iter()), |row| {
        Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, i64>(2)?,
            row.get::<_, String>(3)?,
            row.get::<_, String>(4)?,
            row.get::<_, String>(5)?,
            row.get::<_, String>(6)?,
            row.get::<_, f64>(7)?,
        ))
    })?;

    struct Agg {
        title: String,
        feed_id: i64,
        feed_title: String,
        feed_category: String,
        published_at: String,
        shared: Vec<(String, f64, bool)>,
        seen: HashSet<String>,
        base: f64,
    }

    let mut aggs: HashMap<i64, Agg> = HashMap::new();
    for row in rows {
        let (other_id, title, feed_id, feed_title, feed_category, published_at, concept, other_w) =
            row?;
        let Some((display, my_w, idf)) = weight_of.get(&concept) else {
            continue;
        };
        let entry = aggs.entry(other_id).or_insert_with(|| Agg {
            title,
            feed_id,
            feed_title,
            feed_category,
            published_at,
            shared: Vec::new(),
            seen: HashSet::new(),
            base: 0.0,
        });
        if !entry.seen.insert(concept) {
            continue;
        }
        let contrib = my_w.min(other_w) * idf;
        entry.base += contrib;
        entry
            .shared
            .push((display.clone(), contrib, *my_w >= STRONG_CONCEPT_WEIGHT));
    }
    drop(stmt);

    let now_utc = chrono::Utc::now();
    let mut hits: Vec<(String, RelatedArticle)> = aggs
        .into_iter()
        .filter_map(|(other_id, agg)| {
            let strong = agg.shared.iter().any(|(_, _, is_strong)| *is_strong);
            if agg.shared.len() < 2 && !strong {
                return None;
            }
            let cross_feed = agg.feed_id != source_feed;
            let cross_category = agg.feed_category != source_category;
            let mut score = agg.base;
            if cross_feed {
                score *= CROSS_FEED_BOOST;
            }
            if cross_category {
                score *= CROSS_CATEGORY_BOOST;
            }
            // Gentle recency decay so timely coverage beats years-old coincidences.
            if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(&agg.published_at) {
                let age_days = (now_utc - dt.with_timezone(&chrono::Utc))
                    .num_days()
                    .max(0) as f64;
                let recency = 1.0 / (1.0 + age_days / 60.0);
                score *= 0.65 + 0.35 * recency;
            }
            let mut shared = agg.shared;
            shared.sort_by(|a, b| {
                b.1.partial_cmp(&a.1)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then_with(|| a.0.cmp(&b.0))
            });
            let shared_concepts = shared
                .into_iter()
                .take(4)
                .map(|(label, _, _)| label)
                .collect();
            Some((
                agg.published_at,
                RelatedArticle {
                    article_id: other_id,
                    title: agg.title,
                    feed_id: agg.feed_id,
                    feed_title: agg.feed_title,
                    feed_category: agg.feed_category,
                    shared_concepts,
                    score,
                    cross_feed,
                    cross_category,
                },
            ))
        })
        .collect();

    hits.sort_by(|a, b| {
        b.1.score
            .partial_cmp(&a.1.score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| b.0.cmp(&a.0))
    });
    hits.truncate(limit);
    Ok(hits.into_iter().map(|(_, hit)| hit).collect())
}

pub fn list_article_concepts(
    conn: &Connection,
    article_id: i64,
) -> Result<Vec<(String, String, f64)>> {
    let mut stmt = conn.prepare(
        "SELECT display, kind, weight FROM article_concepts
         WHERE article_id = ?1 AND kind != 'index_state'
         ORDER BY weight DESC, display COLLATE NOCASE ASC",
    )?;
    let rows = stmt.query_map(params![article_id], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, f64>(2)?,
        ))
    })?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

/// Turns a user search box into an FTS5 expression. Tokens are alphanumeric only,
/// so quotes and operators in the input cannot change the query shape.
pub fn fts_match_expression(query: &str) -> Option<String> {
    let mut parts = Vec::new();
    for raw in query.split_whitespace() {
        if parts.len() >= 8 {
            break;
        }
        let token: String = raw
            .chars()
            .filter(|ch| ch.is_alphanumeric() || *ch == '\'' || *ch == '-' || *ch == '_')
            .collect();
        let token = token.trim_matches(|ch: char| matches!(ch, '\'' | '-' | '_'));
        if token.chars().count() < 2 {
            continue;
        }
        // Boolean words are matched as terms, never as FTS operators.
        if matches!(token.to_ascii_lowercase().as_str(), "and" | "or" | "not" | "near") {
            continue;
        }
        // Quote tokens containing hyphens or apostrophes so FTS5 never treats
        // `-` as NOT-column or `'` as a syntax error (e.g. `gpt-5`, `O'Reilly`).
        if token.contains('-') || token.contains('\'') {
            parts.push(format!("\"{token}\"*"));
        } else {
            parts.push(format!("{token}*"));
        }
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join(" AND "))
    }
}

pub fn search_fts(conn: &Connection, query: &str) -> Result<Vec<i64>> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }
    let mut stmt =
        conn.prepare("SELECT rowid FROM articles_fts WHERE articles_fts MATCH ?1 ORDER BY rowid")?;
    let rows = stmt.query_map(params![trimmed], |row| row.get::<_, i64>(0))?;
    let mut ids = Vec::new();
    for row in rows {
        ids.push(row?);
    }
    Ok(ids)
}

/// Pulls proper nouns, acronyms, technologies, and title topics out of local text.
pub fn extract_concepts(title: &str, body: &str) -> Vec<ExtractedConcept> {
    let title_tokens = tokenize(title, true);
    let body_tokens = tokenize(body, false);
    let mut title_used = vec![false; title_tokens.len()];
    let mut body_used = vec![false; body_tokens.len()];
    let mut found: HashMap<String, Accum> = HashMap::new();

    take_phrases(&title_tokens, &mut title_used, &mut found, 3.0);
    take_phrases(&body_tokens, &mut body_used, &mut found, 2.2);
    // Acronyms, mixed-case tokens, and gazetteer terms still count when they
    // sit inside a multi-word name. "SQLite FTS5" keeps both pieces.
    take_acronyms(&title_tokens, &body_tokens, &mut found);
    take_mixed(&title_tokens, &mut found, 2.4);
    take_mixed(&body_tokens, &mut found, 1.6);
    take_gazetteer_phrases(&title_tokens, &mut found, 2.4);
    take_gazetteer_phrases(&body_tokens, &mut found, 1.5);
    take_gazetteer_tokens(&title_tokens, &mut found, 2.4);
    take_gazetteer_tokens(&body_tokens, &mut found, 1.5);
    take_single_proper_nouns(
        &title_tokens,
        &title_used,
        &body_tokens,
        &body_used,
        &mut found,
    );
    take_title_topics(&title_tokens, &title_used, &body_tokens, &mut found);

    let mut concepts: Vec<ExtractedConcept> = found
        .into_iter()
        .map(|(norm, acc)| ExtractedConcept {
            norm,
            display: acc.display,
            kind: acc.kind,
            weight: acc.weight,
        })
        .collect();
    concepts.sort_by(|a, b| {
        b.weight
            .partial_cmp(&a.weight)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| b.display.len().cmp(&a.display.len()))
            .then_with(|| a.norm.cmp(&b.norm))
    });
    concepts.truncate(MAX_CONCEPTS);
    concepts
}

type ArticleTextRow = (String, String, String, Option<String>);

fn load_article_text(conn: &Connection, article_id: i64) -> Result<Option<ArticleTextRow>> {
    let row = conn
        .query_row(
            "SELECT title, summary, content_text, full_content_text
             FROM articles WHERE id = ?1",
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
        .optional()?;
    Ok(row)
}

fn stored_hash(conn: &Connection, article_id: i64) -> Result<Option<String>> {
    let hash = conn
        .query_row(
            "SELECT display FROM article_concepts
             WHERE article_id = ?1 AND kind = 'index_state'",
            params![article_id],
            |row| row.get::<_, String>(0),
        )
        .optional()?;
    Ok(hash)
}

fn has_index_state(conn: &Connection, article_id: i64) -> Result<bool> {
    let found: Option<i64> = conn
        .query_row(
            "SELECT 1 FROM article_concepts
             WHERE article_id = ?1 AND kind = 'index_state' LIMIT 1",
            params![article_id],
            |row| row.get(0),
        )
        .optional()?;
    Ok(found.is_some())
}

fn write_index(
    conn: &Connection,
    article_id: i64,
    title: &str,
    fts_body: &str,
    hash: &str,
    concepts: &[ExtractedConcept],
) -> Result<()> {
    let tx = rusqlite::Transaction::new_unchecked(conn, rusqlite::TransactionBehavior::Immediate)?;
    tx.execute(
        "DELETE FROM article_concepts WHERE article_id = ?1",
        params![article_id],
    )?;
    tx.execute(
        "DELETE FROM articles_fts WHERE rowid = ?1",
        params![article_id],
    )?;
    {
        let mut stmt = tx.prepare(
            "INSERT INTO article_concepts (article_id, concept, display, kind, weight)
             VALUES (?1, ?2, ?3, ?4, ?5)",
        )?;
        for concept in concepts {
            stmt.execute(params![
                article_id,
                concept.norm,
                concept.display,
                concept.kind,
                concept.weight
            ])?;
        }
        stmt.execute(params![article_id, "", hash, INDEX_STATE_KIND, 0.0])?;
    }
    tx.execute(
        "INSERT INTO articles_fts (rowid, title, body) VALUES (?1, ?2, ?3)",
        params![article_id, title, fts_body],
    )?;
    tx.commit()?;
    Ok(())
}

fn concept_document_frequencies(
    conn: &Connection,
    mine: &[(String, String, f64)],
) -> Result<HashMap<String, i64>> {
    let placeholders = vec!["?"; mine.len()].join(", ");
    let sql = format!(
        "SELECT concept, COUNT(*) FROM article_concepts
         WHERE kind != 'index_state' AND concept IN ({placeholders})
         GROUP BY concept"
    );
    let bind: Vec<rusqlite::types::Value> = mine
        .iter()
        .map(|(concept, _, _)| rusqlite::types::Value::Text(concept.clone()))
        .collect();
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(params_from_iter(bind.iter()), |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
    })?;
    let mut df = HashMap::new();
    for row in rows {
        let (concept, count) = row?;
        df.insert(concept, count);
    }
    Ok(df)
}

fn indexed_body(summary: &str, content_text: &str, full_content_text: Option<&str>) -> String {
    let full = full_content_text.unwrap_or("").trim();
    let content = content_text.trim();
    let chosen = if full.chars().count() > content.chars().count() {
        full
    } else {
        content
    };
    let summary = summary.trim();
    if summary.is_empty() {
        chosen.to_string()
    } else if chosen.is_empty() || chosen.contains(summary) {
        if chosen.is_empty() {
            summary.to_string()
        } else {
            chosen.to_string()
        }
    } else {
        format!("{summary}\n{chosen}")
    }
}

fn source_hash(title: &str, body: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(title.as_bytes());
    hasher.update(b"\n");
    hasher.update(body.as_bytes());
    let digest = hasher.finalize();
    let mut out = String::with_capacity(digest.len() * 2);
    for byte in digest {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

fn truncate_chars(input: &str, max_chars: usize) -> String {
    if input.chars().count() <= max_chars {
        return input.to_string();
    }
    input.chars().take(max_chars).collect()
}

fn canonical_concept_alias(norm: &str) -> Option<(&'static str, &'static str)> {
    match norm {
        "postgresql" | "postgres sql" => Some(("postgres", "PostgreSQL")),
        "webassembly" => Some(("wasm", "WebAssembly")),
        "k8s" => Some(("kubernetes", "Kubernetes")),
        "golang" => Some(("go", "Go")),
        "large language model" | "large language models" | "llms" => Some(("llm", "LLM")),
        "artificial intelligence" => Some(("ai", "AI")),
        "javascript" | "js" => Some(("javascript", "JavaScript")),
        "typescript" | "ts" => Some(("typescript", "TypeScript")),
        _ => None,
    }
}

fn consider(
    found: &mut HashMap<String, Accum>,
    norm: String,
    mut display: String,
    kind: &'static str,
    weight: f64,
) {
    let mut norm = norm.split_whitespace().collect::<Vec<_>>().join(" ");
    if norm.is_empty() || norm.chars().all(|ch| ch.is_ascii_digit()) {
        return;
    }
    if let Some((canon, canon_display)) = canonical_concept_alias(&norm) {
        norm = canon.to_string();
        display = canon_display.to_string();
    }
    match found.get_mut(&norm) {
        Some(existing) => {
            if weight > existing.weight {
                existing.weight = weight;
                existing.kind = kind;
            }
        }
        None => {
            found.insert(
                norm,
                Accum {
                    display,
                    kind,
                    weight,
                },
            );
        }
    }
}

fn tokenize(input: &str, in_title: bool) -> Vec<Token> {
    let mut tokens = Vec::new();
    let mut buf = String::new();
    let mut sentence_start = true;
    for ch in input.chars() {
        if is_word_char(ch) {
            buf.push(ch);
            continue;
        }
        if flush_token(&mut buf, &mut tokens, sentence_start, in_title) {
            sentence_start = false;
        }
        if matches!(ch, '.' | '!' | '?' | '\n') {
            sentence_start = true;
        }
    }
    flush_token(&mut buf, &mut tokens, sentence_start, in_title);
    tokens
}

fn flush_token(
    buf: &mut String,
    tokens: &mut Vec<Token>,
    sentence_start: bool,
    in_title: bool,
) -> bool {
    if buf.is_empty() {
        return false;
    }
    let raw = std::mem::take(buf);
    let cleaned = raw.trim_matches(|ch: char| matches!(ch, '\'' | '’' | '-'));
    let cleaned = strip_possessive(cleaned);
    if cleaned.is_empty() || cleaned.chars().count() > 60 {
        return false;
    }
    let text = cleaned.to_string();
    let lower = text.to_lowercase();
    tokens.push(Token {
        text,
        lower,
        sentence_start,
        in_title,
    });
    true
}

fn strip_possessive(token: &str) -> &str {
    for suffix in ["'s", "'S", "’s", "’S"] {
        if let Some(stripped) = token.strip_suffix(suffix)
            && !stripped.is_empty()
        {
            return stripped;
        }
    }
    token
}

fn is_word_char(ch: char) -> bool {
    ch.is_alphanumeric() || matches!(ch, '\'' | '’' | '-')
}

fn is_name_word(token: &Token) -> bool {
    let mut chars = token.text.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    let len = token.text.chars().count();
    first.is_uppercase()
        && (2..=40).contains(&len)
        && token.text.chars().any(|ch| ch.is_alphabetic())
        && !is_stopword(&token.lower)
        && !is_headline_filler(&token.lower)
}

fn is_acronym(text: &str) -> bool {
    let mut letters = 0usize;
    let mut len = 0usize;
    for ch in text.chars() {
        len += 1;
        if ch.is_ascii_digit() {
            continue;
        }
        if ch.is_ascii_uppercase() {
            letters += 1;
            continue;
        }
        return false;
    }
    (2..=8).contains(&len) && letters >= 2
}

fn is_mixed_case(text: &str) -> bool {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() < 3 || chars.len() > 40 {
        return false;
    }
    let has_lower = chars.iter().any(|ch| ch.is_lowercase());
    let has_upper = chars.iter().any(|ch| ch.is_uppercase());
    if !has_lower || !has_upper {
        return false;
    }
    chars[0].is_lowercase() || chars.iter().skip(1).any(|ch| ch.is_uppercase())
}

fn take_phrases(
    tokens: &[Token],
    used: &mut [bool],
    found: &mut HashMap<String, Accum>,
    weight: f64,
) {
    let mut index = 0;
    while index < tokens.len() {
        if !is_name_word(&tokens[index]) {
            index += 1;
            continue;
        }
        let mut end = index + 1;
        while end < tokens.len() && end - index < 4 && is_name_word(&tokens[end]) {
            end += 1;
        }
        if end - index >= 2 {
            let display = tokens[index..end]
                .iter()
                .map(|token| token.text.as_str())
                .collect::<Vec<_>>()
                .join(" ");
            let norm = tokens[index..end]
                .iter()
                .map(|token| token.lower.as_str())
                .collect::<Vec<_>>()
                .join(" ");
            consider(found, norm, display, "proper_noun", weight);
            for slot in &mut used[index..end] {
                *slot = true;
            }
            index = end;
        } else {
            index += 1;
        }
    }
}

fn take_acronyms(title: &[Token], body: &[Token], found: &mut HashMap<String, Accum>) {
    let mut counts: HashMap<String, (usize, bool, String)> = HashMap::new();
    for token in title.iter().chain(body.iter()) {
        if !is_acronym(&token.text) || acronym_stops().contains(token.lower.as_str()) {
            continue;
        }
        let entry = counts
            .entry(token.lower.clone())
            .or_insert_with(|| (0, false, token.text.clone()));
        entry.0 += 1;
        if token.in_title {
            entry.1 = true;
        }
    }
    for (norm, (count, in_title, display)) in counts {
        if !in_title && count < 2 {
            continue;
        }
        let weight = if in_title { 2.6 } else { 1.8 };
        consider(found, norm, display, "acronym", weight);
    }
}

fn take_mixed(tokens: &[Token], found: &mut HashMap<String, Accum>, weight: f64) {
    for token in tokens {
        if is_stopword(&token.lower) || !is_mixed_case(&token.text) {
            continue;
        }
        consider(
            found,
            token.lower.clone(),
            token.text.clone(),
            "technology",
            weight,
        );
    }
}

fn take_gazetteer_phrases(tokens: &[Token], found: &mut HashMap<String, Accum>, weight: f64) {
    let phrases = gazetteer_phrases();
    for width in [3usize, 2] {
        if tokens.len() < width {
            continue;
        }
        for window in tokens.windows(width) {
            let norm = window
                .iter()
                .map(|token| token.lower.as_str())
                .collect::<Vec<_>>()
                .join(" ");
            if !phrases.contains(norm.as_str()) {
                continue;
            }
            let display = window
                .iter()
                .map(|token| token.text.as_str())
                .collect::<Vec<_>>()
                .join(" ");
            consider(found, norm, display, "technology", weight);
        }
    }
}

fn take_gazetteer_tokens(tokens: &[Token], found: &mut HashMap<String, Accum>, weight: f64) {
    let gazetteer = gazetteer_terms();
    for token in tokens {
        if !gazetteer.contains(token.lower.as_str()) {
            continue;
        }
        consider(
            found,
            token.lower.clone(),
            token.text.clone(),
            "technology",
            weight,
        );
    }
}

fn take_single_proper_nouns(
    title: &[Token],
    title_used: &[bool],
    body: &[Token],
    body_used: &[bool],
    found: &mut HashMap<String, Accum>,
) {
    let mut counts: HashMap<String, (usize, bool, bool, String)> = HashMap::new();
    for (tokens, used) in [(title, title_used), (body, body_used)] {
        for (token, consumed) in tokens.iter().zip(used.iter()) {
            if *consumed || !is_name_word(token) {
                continue;
            }
            let entry = counts
                .entry(token.lower.clone())
                .or_insert_with(|| (0, false, false, token.text.clone()));
            entry.0 += 1;
            if !token.sentence_start {
                entry.1 = true;
            }
            if token.in_title {
                entry.2 = true;
            }
        }
    }
    for (norm, (count, mid_sentence, in_title, display)) in counts {
        if count < 2 || !mid_sentence {
            continue;
        }
        let weight = if in_title { 2.0 } else { 1.4 };
        consider(found, norm, display, "proper_noun", weight);
    }
}

fn take_title_topics(
    title: &[Token],
    used: &[bool],
    body: &[Token],
    found: &mut HashMap<String, Accum>,
) {
    let body_words: HashSet<&str> = body.iter().map(|token| token.lower.as_str()).collect();
    let mut added = 0usize;
    for (token, consumed) in title.iter().zip(used.iter()) {
        if added >= MAX_TITLE_TOPICS || *consumed || is_stopword(&token.lower) {
            continue;
        }
        if is_headline_filler(&token.lower) || !body_words.contains(token.lower.as_str()) {
            continue;
        }
        let len = token.lower.chars().count();
        if len < 4 || token.lower.chars().all(|ch| ch.is_ascii_digit()) {
            continue;
        }
        if found.contains_key(&token.lower) {
            continue;
        }
        consider(found, token.lower.clone(), token.text.clone(), "topic", 1.0);
        added += 1;
    }
}

fn is_headline_filler(lower: &str) -> bool {
    headline_fillers().contains(lower)
}

fn headline_fillers() -> &'static HashSet<&'static str> {
    static WORDS: OnceLock<HashSet<&'static str>> = OnceLock::new();
    WORDS.get_or_init(|| {
        [
            "will", "leaves", "left", "leaving", "major", "gifts", "gift", "family", "families",
            "staff", "orders", "order", "ordered", "probe", "probes", "collects", "collect",
            "collected", "sample", "samples", "former", "death", "dead", "eerie", "comments",
            "comment", "officers", "officer", "testify", "testifies", "testified", "approved",
            "approve", "capture", "captures", "captured", "senior", "linked", "says", "said",
            "saying", "report", "reports", "reported", "update", "updates", "updated", "official",
            "officials", "plan", "plans", "deal", "deals", "announces", "announced", "reveals",
            "revealed", "confirms", "confirmed", "breaking", "latest", "new", "live", "big", "top",
            "best", "first", "next", "last", "early", "late", "local", "global", "national",
            "public", "private", "current", "today", "yesterday", "people", "group", "team",
            "company", "government", "world", "news", "story", "stories", "video", "full",
        ]
        .into_iter()
        .collect()
    })
}

fn is_stopword(lower: &str) -> bool {
    stopwords().contains(lower)
}

fn stopwords() -> &'static HashSet<&'static str> {
    static WORDS: OnceLock<HashSet<&'static str>> = OnceLock::new();
    WORDS.get_or_init(|| {
        [
            "a",
            "an",
            "the",
            "of",
            "and",
            "or",
            "but",
            "if",
            "then",
            "than",
            "so",
            "to",
            "in",
            "on",
            "for",
            "with",
            "at",
            "by",
            "from",
            "as",
            "into",
            "over",
            "after",
            "before",
            "about",
            "between",
            "through",
            "during",
            "without",
            "within",
            "via",
            "per",
            "vs",
            "versus",
            "is",
            "are",
            "was",
            "were",
            "be",
            "been",
            "being",
            "am",
            "do",
            "does",
            "did",
            "doing",
            "have",
            "has",
            "had",
            "having",
            "it",
            "its",
            "this",
            "that",
            "these",
            "those",
            "there",
            "here",
            "you",
            "your",
            "yours",
            "we",
            "our",
            "ours",
            "they",
            "their",
            "them",
            "he",
            "she",
            "his",
            "her",
            "hers",
            "him",
            "i",
            "me",
            "my",
            "mine",
            "not",
            "no",
            "nor",
            "yes",
            "can",
            "will",
            "would",
            "could",
            "should",
            "may",
            "might",
            "must",
            "shall",
            "just",
            "also",
            "only",
            "even",
            "still",
            "already",
            "very",
            "more",
            "most",
            "other",
            "some",
            "such",
            "any",
            "all",
            "each",
            "few",
            "both",
            "own",
            "same",
            "too",
            "new",
            "how",
            "why",
            "what",
            "when",
            "where",
            "who",
            "which",
            "whom",
            "whose",
            "while",
            "although",
            "though",
            "since",
            "until",
            "unless",
            "because",
            "out",
            "up",
            "down",
            "off",
            "again",
            "further",
            "once",
            "under",
            "onto",
            "upon",
            "across",
            "against",
            "among",
            "around",
            "back",
            "really",
            "much",
            "well",
            "like",
            "one",
            "two",
            "three",
            "first",
            "second",
            "next",
            "last",
            "many",
            "says",
            "said",
            "say",
            "according",
            "report",
            "reports",
            "reported",
            "reporting",
            "breaking",
            "update",
            "updates",
            "updated",
            "updating",
            "exclusive",
            "opinion",
            "analysis",
            "video",
            "watch",
            "live",
            "photo",
            "photos",
            "newsletter",
            "subscribe",
            "read",
            "click",
            "source",
            "latest",
            "news",
            "post",
            "posts",
            "article",
            "articles",
            "today",
            "yesterday",
            "tomorrow",
            "week",
            "year",
            "years",
            "day",
            "days",
            "time",
            "mr",
            "mrs",
            "ms",
            "dr",
            "prof",
            "inc",
            "ltd",
            "llc",
            "corp",
            "com",
            "www",
            "http",
            "https",
            "using",
            "used",
            "use",
            "make",
            "made",
            "get",
            "got",
            "merges",
            "merged",
            "merging",
            "holds",
            "hold",
            "holding",
            "held",
            "lands",
            "land",
            "landed",
            "announces",
            "announced",
            "announcing",
            "releases",
            "released",
            "releasing",
            "release",
            "ships",
            "shipped",
            "shipping",
            "launches",
            "launched",
            "launching",
            "introduces",
            "introduced",
            "introducing",
            "reveals",
            "revealed",
            "revealing",
            "shows",
            "showed",
            "shown",
            "showing",
            "brings",
            "brought",
            "comes",
            "came",
            "takes",
            "took",
            "taken",
            "makes",
            "sets",
            "set",
            "adds",
            "added",
            "adding",
            "drops",
            "dropped",
            "cuts",
            "cut",
            "hits",
            "hit",
            "sees",
            "saw",
            "seen",
            "calls",
            "called",
            "plans",
            "planned",
            "expected",
            "expects",
            "continues",
            "continued",
            "remains",
            "remained",
            "includes",
            "included",
            "offers",
            "offered",
            "provides",
            "provided",
            "notes",
            "note",
            "monday",
            "tuesday",
            "wednesday",
            "thursday",
            "friday",
            "saturday",
            "sunday",
            "january",
            "february",
            "march",
            "april",
            "june",
            "july",
            "august",
            "september",
            "october",
            "november",
            "december",
        ]
        .into_iter()
        .collect()
    })
}

fn acronym_stops() -> &'static HashSet<&'static str> {
    static WORDS: OnceLock<HashSet<&'static str>> = OnceLock::new();
    WORDS.get_or_init(|| {
        [
            "us", "uk", "eu", "un", "ok", "am", "pm", "tv", "id", "url", "uri", "rss", "xml",
            "html", "css", "pdf", "utc", "gmt", "faq", "tbd", "eta", "fyi", "imo", "diy", "ceo",
            "cfo", "cto", "gdp", "pr", "vs", "est", "pst", "edt", "cst", "mst", "api", "js",
            "json", "http", "https", "www", "jpg", "png", "gif", "svg", "mp3", "mp4", "ai", "os",
            "pc", "it", "ui", "ux", "qa", "hr", "io", "nsfw", "asap", "tldr", "via",
        ]
        .into_iter()
        .collect()
    })
}

fn gazetteer_terms() -> &'static HashSet<&'static str> {
    static WORDS: OnceLock<HashSet<&'static str>> = OnceLock::new();
    WORDS.get_or_init(|| {
        [
            "rust",
            "python",
            "javascript",
            "typescript",
            "sqlite",
            "fts5",
            "wayland",
            "hyprland",
            "linux",
            "kubernetes",
            "webgpu",
            "gpu",
            "cpu",
            "llm",
            "fediverse",
            "docker",
            "postgres",
            "postgresql",
            "graphql",
            "wasm",
            "webassembly",
            "neovim",
            "emacs",
            "github",
            "gitlab",
            "bitcoin",
            "nvidia",
            "systemd",
            "pipewire",
            "flatpak",
            "nixos",
            "firefox",
            "chromium",
            "android",
            "macos",
            "riscv",
            "vulkan",
            "ollama",
            "openai",
            "anthropic",
            "omarchy",
            "gpui",
            "zig",
            "terraform",
            "redis",
            "nginx",
            "llvm",
            "clang",
            "cuda",
            "activitypub",
            "mastodon",
            "tailscale",
            "wireguard",
            "btrfs",
            "zfs",
            "sway",
            "mysql",
            "mongodb",
            "kafka",
            "grpc",
        ]
        .into_iter()
        .collect()
    })
}

fn gazetteer_phrases() -> &'static HashSet<&'static str> {
    static PHRASES: OnceLock<HashSet<&'static str>> = OnceLock::new();
    PHRASES.get_or_init(|| {
        [
            "machine learning",
            "large language model",
            "large language models",
        ]
        .into_iter()
        .collect()
    })
}
