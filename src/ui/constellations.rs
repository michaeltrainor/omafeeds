use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::{Arc, Mutex};

use chrono::{DateTime, Utc};
use gpui::{
    Bounds, Context, Hsla, MouseButton, MouseDownEvent, MouseMoveEvent, PathBuilder, Pixels, Point,
    ScrollHandle, SharedString, Window, canvas, div, fill, point, prelude::*, px, relative, size,
};

use crate::models::{
    Article, BriefWindow, DailyBriefEdition, NavTarget, SortOrder, truncate_clean,
};
use crate::theme::OmarchyTheme;
use crate::ui::app::OmafeedsApp;

pub const CONSTELLATION_MIN_TARGET_NODES: usize = 15;
pub const CONSTELLATION_MAX_NODES: usize = 25;
pub const CONSTELLATION_MAX_EDGES: usize = 36;
pub const CONSTELLATION_MAX_DEGREE: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EdgeKind {
    Triggers,
    Explains,
    Contradicts,
    BuildsOn,
}

impl EdgeKind {
    pub fn all() -> [Self; 4] {
        [
            Self::Triggers,
            Self::Explains,
            Self::Contradicts,
            Self::BuildsOn,
        ]
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::Triggers => "Triggers",
            Self::Explains => "Explains",
            Self::Contradicts => "Contradicts",
            Self::BuildsOn => "Builds on",
        }
    }

    pub fn glyph(&self) -> &'static str {
        match self {
            Self::Triggers => "⚡",
            Self::Explains => "◈",
            Self::Contradicts => "⊘",
            Self::BuildsOn => "↗",
        }
    }

    pub fn color(&self, t: &OmarchyTheme) -> Hsla {
        match self {
            Self::Triggers => t.orange,
            Self::Explains => t.cyan,
            Self::Contradicts => t.red,
            Self::BuildsOn => t.green,
        }
    }

    pub fn verb_phrase(&self) -> &'static str {
        match self {
            Self::Triggers => "triggers follow-on developments in",
            Self::Explains => "provides deeper context explaining",
            Self::Contradicts => "presents a contrasting perspective to",
            Self::BuildsOn => "builds on shared reporting with",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EdgeSource {
    Heuristic,
    DailyBriefCluster,
    AiBridge,
}

impl EdgeSource {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Heuristic => "Topic Synthesis",
            Self::DailyBriefCluster => "Daily Brief Cluster",
            Self::AiBridge => "✦ AI Bridge",
        }
    }
}

/// Optional AI-authored relationship bridge that can be ingested directly into
/// [`build_constellation`] by sibling intelligence features.
#[derive(Debug, Clone, PartialEq)]
pub struct ConstellationBridge {
    pub from_article_id: i64,
    pub to_article_id: i64,
    pub kind: EdgeKind,
    pub confidence: f32,
    pub explanation: String,
    pub shared_topics: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct ConstellationNode {
    pub article_id: i64,
    pub title: String,
    pub feed_title: String,
    pub category: String,
    pub domain: String,
    pub url: String,
    pub published_at: DateTime<Utc>,
    pub relative_time: String,
    pub excerpt: String,
    pub ai_summary: Option<String>,
    pub is_read: bool,
    pub is_starred: bool,
    pub importance: f32,
    pub topics: Vec<String>,
    pub brief_cluster: Option<String>,
    /// Normalized canvas coordinates in `[0.0, 1.0]`.
    pub x: f32,
    pub y: f32,
}

#[derive(Debug, Clone)]
pub struct ConstellationEdge {
    pub id: usize,
    pub from_idx: usize,
    pub to_idx: usize,
    pub kind: EdgeKind,
    pub weight: f32,
    pub shared_topics: Vec<String>,
    pub explanation: String,
    pub source: EdgeSource,
}

#[derive(Debug, Clone, Default)]
pub struct ConstellationGraph {
    pub nodes: Vec<ConstellationNode>,
    pub edges: Vec<ConstellationEdge>,
    pub categories: Vec<String>,
    pub domains: Vec<String>,
}

pub struct ConstellationState {
    pub graph: ConstellationGraph,
    pub window: BriefWindow,
    pub category_filter: Option<String>,
    pub domain_filter: Option<String>,
    pub edge_kind_filter: Option<EdgeKind>,
    pub hovered_node: Option<usize>,
    pub selected_node: Option<usize>,
    pub hovered_edge: Option<usize>,
    pub selected_edge: Option<usize>,
    pub ai_bridges: Vec<ConstellationBridge>,
    pub inspector_scroll: ScrollHandle,
    pub canvas_bounds: Arc<Mutex<Option<Bounds<Pixels>>>>,
}

impl Default for ConstellationState {
    fn default() -> Self {
        Self {
            graph: ConstellationGraph::default(),
            window: BriefWindow::ThisWeek,
            category_filter: None,
            domain_filter: None,
            edge_kind_filter: None,
            hovered_node: None,
            selected_node: None,
            hovered_edge: None,
            selected_edge: None,
            ai_bridges: Vec::new(),
            inspector_scroll: ScrollHandle::new(),
            canvas_bounds: Arc::new(Mutex::new(None)),
        }
    }
}

impl ConstellationState {
    pub fn clear_selection(&mut self) -> bool {
        let had = self.selected_node.is_some() || self.selected_edge.is_some();
        self.selected_node = None;
        self.selected_edge = None;
        had
    }

    pub fn reset_filters(&mut self) {
        self.category_filter = None;
        self.domain_filter = None;
        self.edge_kind_filter = None;
        self.selected_node = None;
        self.selected_edge = None;
        self.hovered_node = None;
        self.hovered_edge = None;
    }

    pub fn node_matches_filters(&self, node: &ConstellationNode) -> bool {
        if let Some(cat) = &self.category_filter
            && &node.category != cat
        {
            return false;
        }
        if let Some(dom) = &self.domain_filter
            && &node.domain != dom
        {
            return false;
        }
        true
    }

    pub fn edge_matches_filters(&self, edge: &ConstellationEdge) -> bool {
        if let Some(kind) = self.edge_kind_filter
            && edge.kind != kind
        {
            return false;
        }
        let Some(from) = self.graph.nodes.get(edge.from_idx) else {
            return false;
        };
        let Some(to) = self.graph.nodes.get(edge.to_idx) else {
            return false;
        };
        self.node_matches_filters(from) && self.node_matches_filters(to)
    }
}

// --- Pure Graph Builder & Layout Engine ---

const STOPWORDS: &[&str] = &[
    "about", "after", "again", "against", "almost", "already", "also", "always", "among", "another",
    "around", "article", "because", "before", "being", "below", "between", "beyond", "build",
    "building", "could", "daily", "during", "every", "first", "found", "from", "going", "great",
    "have", "having", "here", "into", "just", "know", "large", "later", "latest", "like", "make",
    "making", "many", "maybe", "might", "more", "most", "much", "must", "need", "never", "news",
    "next", "only", "other", "over", "part", "people", "post", "really", "report", "right", "said",
    "same", "says", "should", "show", "since", "small", "some", "something", "start", "still",
    "story", "such", "take", "than", "that", "their", "them", "then", "there", "these", "they",
    "thing", "think", "this", "those", "through", "time", "today", "under", "update", "using",
    "very", "want", "week", "well", "were", "what", "when", "where", "which", "while", "will",
    "with", "within", "without", "work", "world", "would", "year", "years", "your",
];

const EXPLAINER_CUES: &[&str] = &[
    "explain", "explainer", "explained", "guide", "deep dive", "deep-dive", "how ", "why ",
    "understanding", "breakdown", "anatomy", "primer", "analysis", "inside ", "overview",
    "walkthrough", "demystif", "behind ",
];

const CONTRADICTION_CUES: &[&str] = &[
    "but ", "however", "critique", "critic", "myth", "wrong", "rebuttal", "debate", "against",
    "versus", " vs ", "flaw", "problem with", "overrated", "skeptic", "pushback", "contrary",
    "dispute", "fails", "failed", "warning", "risk", "ban ", "lawsuit", "backlash",
];

const TRIGGER_CUES: &[&str] = &[
    "after ", "following", "response", "react", "fallout", "impact", "leads to", "sparks",
    "triggers", "prompt", "forces", "pushes", "launch", "release", "announces", "announced",
    "acquires", "outage", "breach", "vulnerability", "patch", "fix", "policy", "ruling",
];

pub fn extract_domain(url: &str) -> String {
    url::Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_string))
        .map(|h| h.strip_prefix("www.").unwrap_or(&h).to_lowercase())
        .filter(|h| !h.is_empty())
        .unwrap_or_else(|| "local".into())
}

pub fn extract_topic_tokens(title: &str, summary: &str, category: &str) -> Vec<String> {
    let stop: HashSet<&str> = STOPWORDS.iter().copied().collect();
    let cat_tokens: HashSet<String> = category
        .split(|c: char| !c.is_alphanumeric())
        .map(|s| s.to_lowercase())
        .filter(|s| s.len() >= 3)
        .collect();
    let mut scores: HashMap<String, u32> = HashMap::new();

    let mut add_words = |text: &str, weight: u32| {
        for raw in text.split(|c: char| !c.is_alphanumeric() && c != '-' && c != '+') {
            let token = raw.trim_matches(|c: char| c == '-' || c == '+').to_lowercase();
            if token.len() < 3 || token.len() > 28 {
                continue;
            }
            if token.chars().all(|c| c.is_ascii_digit()) {
                continue;
            }
            if stop.contains(token.as_str()) || cat_tokens.contains(&token) {
                continue;
            }
            *scores.entry(token).or_insert(0) += weight;
        }
    };

    add_words(title, 4);
    add_words(summary, 1);

    let mut ranked: Vec<(String, u32)> = scores.into_iter().collect();
    ranked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    ranked.into_iter().take(12).map(|(tok, _)| tok).collect()
}

struct BriefMeta {
    boost: f32,
    cluster_label: String,
    is_deep_read: bool,
}

fn collect_brief_metadata(
    edition: Option<&DailyBriefEdition>,
) -> (HashMap<i64, BriefMeta>, Vec<(i64, i64, String)>) {
    let mut meta: HashMap<i64, BriefMeta> = HashMap::new();
    let mut cluster_pairs: Vec<(i64, i64, String)> = Vec::new();

    let Some(ed) = edition else {
        return (meta, cluster_pairs);
    };

    let mut register_story = |story: &crate::models::BriefStory,
                              boost: f32,
                              cluster_label: String,
                              is_deep_read: bool| {
        meta.entry(story.article_id)
            .and_modify(|m| {
                m.boost = m.boost.max(boost);
                m.is_deep_read |= is_deep_read;
            })
            .or_insert(BriefMeta {
                boost,
                cluster_label: cluster_label.clone(),
                is_deep_read,
            });
        for cov in &story.also_covered_by {
            meta.entry(cov.article_id)
                .and_modify(|m| {
                    m.boost = m.boost.max(boost * 0.85);
                })
                .or_insert(BriefMeta {
                    boost: boost * 0.85,
                    cluster_label: cluster_label.clone(),
                    is_deep_read,
                });
            if cov.article_id != story.article_id {
                cluster_pairs.push((story.article_id, cov.article_id, cluster_label.clone()));
            }
        }
    };

    if let Some(lead) = &ed.lead_story {
        register_story(lead, 3.0, "Lead Story".into(), false);
    }
    for story in &ed.top_stories {
        register_story(story, 2.2, "Top Stories".into(), false);
    }
    for section in &ed.sections {
        for story in &section.stories {
            register_story(story, 1.6, section.title.clone(), false);
        }
    }
    for story in &ed.deep_reads {
        register_story(story, 1.9, "Deep Reads".into(), true);
    }

    (meta, cluster_pairs)
}

fn contains_any_cue(haystack_lower: &str, cues: &[&str]) -> bool {
    cues.iter().any(|cue| haystack_lower.contains(cue))
}

/// Builds a clean 15–25 node Story Constellation from recent articles, an optional
/// parsed [`DailyBriefEdition`], and optional AI-authored [`ConstellationBridge`]s,
/// then computes deterministic radial + force-directed coordinates.
pub fn build_constellation(
    articles: &[Article],
    edition: Option<&DailyBriefEdition>,
    bridges: &[ConstellationBridge],
    window: BriefWindow,
    now: DateTime<Utc>,
) -> ConstellationGraph {
    if articles.is_empty() {
        return ConstellationGraph::default();
    }

    let (brief_meta, cluster_pairs) = collect_brief_metadata(edition);

    // Filter to requested window, widening automatically if fewer than 15 stories match.
    let cutoff = window.cutoff(now);
    let mut candidates: Vec<&Article> = articles
        .iter()
        .filter(|a| a.published_at >= cutoff)
        .collect();
    if candidates.len() < CONSTELLATION_MIN_TARGET_NODES && window != BriefWindow::ThisWeek {
        let week_cutoff = BriefWindow::ThisWeek.cutoff(now);
        candidates = articles
            .iter()
            .filter(|a| a.published_at >= week_cutoff)
            .collect();
    }
    if candidates.len() < CONSTELLATION_MIN_TARGET_NODES {
        candidates = articles.iter().collect();
    }

    // Score each candidate deterministically: Daily Brief prominence, recency, star/unread, and content richness.
    let mut scored: Vec<(&Article, f32)> = candidates
        .into_iter()
        .map(|a| {
            let age_hours = now
                .signed_duration_since(a.published_at)
                .num_hours()
                .max(0) as f32;
            let recency = (1.0 / (1.0 + age_hours / 36.0)) * 2.0;
            let brief_boost = brief_meta.get(&a.id).map(|m| m.boost).unwrap_or(0.0);
            let star_boost = if a.is_starred { 0.9 } else { 0.0 };
            let unread_boost = if !a.is_read { 0.35 } else { 0.0 };
            let ai_boost = if a.ai_summary.is_some() { 0.25 } else { 0.0 };
            let score = recency + brief_boost + star_boost + unread_boost + ai_boost;
            (a, score)
        })
        .collect();

    scored.sort_by(|a, b| {
        b.1.total_cmp(&a.1)
            .then_with(|| b.0.published_at.cmp(&a.0.published_at))
            .then_with(|| a.0.id.cmp(&b.0.id))
    });

    // Category-balanced selection up to CONSTELLATION_MAX_NODES (25):
    // First pass ensures at most 6 per category so one noisy feed doesn't crowd out the map;
    // second pass fills remaining slots up to 25 if needed.
    let mut selected: Vec<(&Article, f32)> = Vec::with_capacity(CONSTELLATION_MAX_NODES);
    let mut selected_ids: HashSet<i64> = HashSet::new();
    let mut cat_counts: HashMap<&str, usize> = HashMap::new();

    for &(art, score) in &scored {
        if selected.len() >= CONSTELLATION_MAX_NODES {
            break;
        }
        let count = cat_counts.entry(art.feed_category.as_str()).or_insert(0);
        if *count < 6 {
            *count += 1;
            selected.push((art, score));
            selected_ids.insert(art.id);
        }
    }
    for &(art, score) in &scored {
        if selected.len() >= CONSTELLATION_MAX_NODES {
            break;
        }
        if selected_ids.insert(art.id) {
            selected.push((art, score));
        }
    }

    // Build nodes
    let mut nodes: Vec<ConstellationNode> = selected
        .into_iter()
        .map(|(art, score)| {
            let topics = extract_topic_tokens(&art.title, &art.summary, &art.feed_category);
            let brief_cluster = brief_meta
                .get(&art.id)
                .map(|m| m.cluster_label.clone());
            ConstellationNode {
                article_id: art.id,
                title: art.title.clone(),
                feed_title: art.feed_title.clone(),
                category: if art.feed_category.trim().is_empty() {
                    "General".into()
                } else {
                    art.feed_category.clone()
                },
                domain: extract_domain(&art.url),
                url: art.url.clone(),
                published_at: art.published_at,
                relative_time: art.relative_time(),
                excerpt: art.excerpt(200),
                ai_summary: art.ai_summary.clone(),
                is_read: art.is_read,
                is_starred: art.is_starred,
                importance: score,
                topics,
                brief_cluster,
                x: 0.5,
                y: 0.5,
            }
        })
        .collect();

    let id_to_idx: HashMap<i64, usize> = nodes
        .iter()
        .enumerate()
        .map(|(i, n)| (n.article_id, i))
        .collect();

    // Precompute token sets & lowercased titles/excerpts for edge classification
    let token_sets: Vec<HashSet<&str>> = nodes
        .iter()
        .map(|n| n.topics.iter().map(String::as_str).collect())
        .collect();
    let lower_blobs: Vec<String> = nodes
        .iter()
        .map(|n| format!("{} {}", n.title.to_lowercase(), n.excerpt.to_lowercase()))
        .collect();

    // Candidate edges keyed by unordered pair (min_idx, max_idx) so we never duplicate pairs.
    #[derive(Clone)]
    struct CandEdge {
        from_idx: usize,
        to_idx: usize,
        kind: EdgeKind,
        weight: f32,
        shared_topics: Vec<String>,
        explanation: String,
        source: EdgeSource,
    }

    let mut pair_edges: BTreeMap<(usize, usize), CandEdge> = BTreeMap::new();

    // 1. Ingest Daily Brief explicit cluster pairs (`also_covered_by`)
    for (a_id, b_id, cluster_label) in cluster_pairs {
        let (Some(&ia), Some(&ib)) = (id_to_idx.get(&a_id), id_to_idx.get(&b_id)) else {
            continue;
        };
        if ia == ib {
            continue;
        }
        let mut shared: Vec<String> = token_sets[ia]
            .intersection(&token_sets[ib])
            .map(|s| (*s).to_string())
            .collect();
        shared.sort();
        let (from_idx, to_idx) = if nodes[ia].published_at <= nodes[ib].published_at {
            (ia, ib)
        } else {
            (ib, ia)
        };
        let key = (ia.min(ib), ia.max(ib));
        let kind = if contains_any_cue(&lower_blobs[to_idx], CONTRADICTION_CUES)
            || contains_any_cue(&lower_blobs[from_idx], CONTRADICTION_CUES)
        {
            EdgeKind::Contradicts
        } else {
            EdgeKind::BuildsOn
        };
        let topic_note = if shared.is_empty() {
            format!("grouped in Daily Brief's \"{cluster_label}\"")
        } else {
            format!(
                "grouped in \"{cluster_label}\" around {}",
                shared.iter().take(3).cloned().collect::<Vec<_>>().join(", ")
            )
        };
        pair_edges.insert(
            key,
            CandEdge {
                from_idx,
                to_idx,
                kind,
                weight: 1.45,
                shared_topics: shared,
                explanation: format!(
                    "{} {} {} ({}).",
                    nodes[from_idx].feed_title,
                    kind.verb_phrase(),
                    nodes[to_idx].feed_title,
                    topic_note
                ),
                source: EdgeSource::DailyBriefCluster,
            },
        );
    }

    // 2. Pairwise heuristic relationship derivation from shared topics, categories, brief sections & cues
    for i in 0..nodes.len() {
        for j in (i + 1)..nodes.len() {
            let key = (i, j);
            if pair_edges.contains_key(&key) {
                continue;
            }

            let mut shared: Vec<String> = token_sets[i]
                .intersection(&token_sets[j])
                .map(|s| (*s).to_string())
                .collect();
            shared.sort();

            let same_category = nodes[i].category == nodes[j].category;
            let same_brief_section = nodes[i].brief_cluster.is_some()
                && nodes[i].brief_cluster == nodes[j].brief_cluster;

            // Require at least 2 shared topic tokens, or 1 shared token + same category/brief section
            let min_shared = if same_category || same_brief_section {
                1
            } else {
                2
            };
            if shared.len() < min_shared {
                continue;
            }

            let union_len = token_sets[i].union(&token_sets[j]).count().max(1) as f32;
            let jaccard = shared.len() as f32 / union_len;
            let mut weight = jaccard * 2.5 + (shared.len().min(4) as f32) * 0.22;
            if same_brief_section {
                weight += 0.35;
            }
            if nodes[i].brief_cluster.is_some() || nodes[j].brief_cluster.is_some() {
                weight += 0.30;
            }
            if same_category {
                weight += 0.12;
            }

            // Determine chronological order (earlier -> later)
            let (earlier, later) = if nodes[i].published_at <= nodes[j].published_at {
                (i, j)
            } else {
                (j, i)
            };
            let time_gap_hours = nodes[later]
                .published_at
                .signed_duration_since(nodes[earlier].published_at)
                .num_hours();

            let earlier_explainer = contains_any_cue(&lower_blobs[earlier], EXPLAINER_CUES)
                || brief_meta
                    .get(&nodes[earlier].article_id)
                    .is_some_and(|m| m.is_deep_read);
            let later_explainer = contains_any_cue(&lower_blobs[later], EXPLAINER_CUES)
                || brief_meta
                    .get(&nodes[later].article_id)
                    .is_some_and(|m| m.is_deep_read);
            let has_contradiction = contains_any_cue(&lower_blobs[earlier], CONTRADICTION_CUES)
                || contains_any_cue(&lower_blobs[later], CONTRADICTION_CUES);
            let has_trigger = contains_any_cue(&lower_blobs[earlier], TRIGGER_CUES)
                || contains_any_cue(&lower_blobs[later], TRIGGER_CUES);

            let (from_idx, to_idx, kind) = if has_contradiction {
                (later, earlier, EdgeKind::Contradicts)
            } else if later_explainer && !earlier_explainer {
                (later, earlier, EdgeKind::Explains)
            } else if earlier_explainer && !later_explainer {
                (earlier, later, EdgeKind::Explains)
            } else if time_gap_hours >= 4 && (has_trigger || shared.len() >= 2) {
                (earlier, later, EdgeKind::Triggers)
            } else {
                (earlier, later, EdgeKind::BuildsOn)
            };

            let shared_preview = shared
                .iter()
                .take(3)
                .cloned()
                .collect::<Vec<_>>()
                .join(", ");
            let explanation = match kind {
                EdgeKind::Triggers => format!(
                    "Earlier reporting from {} ({}) precedes follow-on coverage in {} on {}.",
                    nodes[from_idx].feed_title,
                    nodes[from_idx].relative_time,
                    nodes[to_idx].feed_title,
                    shared_preview
                ),
                EdgeKind::Explains => format!(
                    "{} offers deeper context and analysis illuminating {}'s coverage of {}.",
                    nodes[from_idx].feed_title, nodes[to_idx].feed_title, shared_preview
                ),
                EdgeKind::Contradicts => format!(
                    "{} and {} frame {} from contrasting angles or critiques.",
                    nodes[from_idx].feed_title, nodes[to_idx].feed_title, shared_preview
                ),
                EdgeKind::BuildsOn => format!(
                    "{} and {} connect via shared themes around {}.",
                    nodes[from_idx].feed_title, nodes[to_idx].feed_title, shared_preview
                ),
            };

            pair_edges.insert(
                key,
                CandEdge {
                    from_idx,
                    to_idx,
                    kind,
                    weight,
                    shared_topics: shared,
                    explanation,
                    source: if same_brief_section {
                        EdgeSource::DailyBriefCluster
                    } else {
                        EdgeSource::Heuristic
                    },
                },
            );
        }
    }

    // 3. Ingest external AI bridges (highest priority — overrides or adds typed edges)
    for bridge in bridges {
        let (Some(&from_idx), Some(&to_idx)) = (
            id_to_idx.get(&bridge.from_article_id),
            id_to_idx.get(&bridge.to_article_id),
        ) else {
            continue;
        };
        if from_idx == to_idx {
            continue;
        }
        let key = (from_idx.min(to_idx), from_idx.max(to_idx));
        let explanation = if bridge.explanation.trim().is_empty() {
            format!(
                "{} {} {}.",
                nodes[from_idx].feed_title,
                bridge.kind.verb_phrase(),
                nodes[to_idx].feed_title
            )
        } else {
            bridge.explanation.trim().to_string()
        };
        pair_edges.insert(
            key,
            CandEdge {
                from_idx,
                to_idx,
                kind: bridge.kind,
                weight: 2.0 + bridge.confidence.clamp(0.0, 1.0),
                shared_topics: bridge.shared_topics.clone(),
                explanation,
                source: EdgeSource::AiBridge,
            },
        );
    }

    // Prune edges deterministically for calm legibility: sort by weight desc, cap per-node degree and total edges.
    let mut sorted_cands: Vec<CandEdge> = pair_edges.into_values().collect();
    sorted_cands.sort_by(|a, b| {
        b.weight
            .total_cmp(&a.weight)
            .then_with(|| a.from_idx.cmp(&b.from_idx))
            .then_with(|| a.to_idx.cmp(&b.to_idx))
    });

    let mut degree = vec![0usize; nodes.len()];
    let mut edges: Vec<ConstellationEdge> = Vec::new();
    for cand in sorted_cands {
        if edges.len() >= CONSTELLATION_MAX_EDGES {
            break;
        }
        let is_ai = cand.source == EdgeSource::AiBridge;
        if !is_ai
            && (degree[cand.from_idx] >= CONSTELLATION_MAX_DEGREE
                || degree[cand.to_idx] >= CONSTELLATION_MAX_DEGREE)
        {
            continue;
        }
        degree[cand.from_idx] += 1;
        degree[cand.to_idx] += 1;
        let id = edges.len();
        edges.push(ConstellationEdge {
            id,
            from_idx: cand.from_idx,
            to_idx: cand.to_idx,
            kind: cand.kind,
            weight: cand.weight,
            shared_topics: cand.shared_topics,
            explanation: cand.explanation,
            source: cand.source,
        });
    }

    let categories: Vec<String> = nodes
        .iter()
        .map(|n| n.category.clone())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let domains: Vec<String> = nodes
        .iter()
        .map(|n| n.domain.clone())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();

    layout_constellation(&mut nodes, &edges);

    ConstellationGraph {
        nodes,
        edges,
        categories,
        domains,
    }
}

/// Deterministic radial sector placement + Fruchterman-Reingold force relaxation
/// + minimum-separation pass, producing normalized coordinates strictly in `[0.08, 0.92]`.
pub fn layout_constellation(nodes: &mut [ConstellationNode], edges: &[ConstellationEdge]) {
    let n = nodes.len();
    if n == 0 {
        return;
    }
    if n == 1 {
        nodes[0].x = 0.5;
        nodes[0].y = 0.5;
        return;
    }

    // Group node indices deterministically by category so related domains form calm sectors.
    let mut by_cat: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (idx, node) in nodes.iter().enumerate() {
        by_cat.entry(node.category.as_str()).or_default().push(idx);
    }

    // Compute degree per node to pull hubs slightly closer to the center.
    let mut degree = vec![0usize; n];
    for e in edges {
        if e.from_idx < n && e.to_idx < n {
            degree[e.from_idx] += 1;
            degree[e.to_idx] += 1;
        }
    }

    let mut ordered_indices: Vec<usize> = Vec::with_capacity(n);
    for mut idxs in by_cat.into_values() {
        idxs.sort_by(|&a, &b| {
            nodes[b]
                .importance
                .total_cmp(&nodes[a].importance)
                .then_with(|| nodes[a].article_id.cmp(&nodes[b].article_id))
        });
        ordered_indices.extend(idxs);
    }

    // Initial deterministic concentric-ring placement
    let mut pos: Vec<(f32, f32)> = vec![(0.5, 0.5); n];
    let mut anchor: Vec<(f32, f32)> = vec![(0.5, 0.5); n];
    for (slot, &idx) in ordered_indices.iter().enumerate() {
        let angle =
            (slot as f32 / n as f32) * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
        let is_hub = degree[idx] >= 2 || nodes[idx].brief_cluster.is_some();
        let radius = if is_hub {
            0.22 + ((slot % 3) as f32) * 0.04
        } else {
            0.34 + ((slot % 2) as f32) * 0.05
        };
        let x = (0.5 + radius * angle.cos()).clamp(0.10, 0.90);
        let y = (0.5 + radius * angle.sin()).clamp(0.10, 0.90);
        pos[idx] = (x, y);
        anchor[idx] = (x, y);
    }

    // Deterministic force-directed relaxation
    let iterations = 90usize;
    let ideal_dist = (0.76 / (n as f32).sqrt()).clamp(0.13, 0.24);
    let repulse_k = ideal_dist * ideal_dist * 0.72;
    let attract_k = 1.0 / ideal_dist;

    for iter in 0..iterations {
        let mut disp = vec![(0.0f32, 0.0f32); n];

        // Pairwise Coulomb repulsion
        for i in 0..n {
            for j in (i + 1)..n {
                let mut dx = pos[i].0 - pos[j].0;
                let mut dy = pos[i].1 - pos[j].1;
                let dist_sq = dx * dx + dy * dy;
                let dist = dist_sq.sqrt().max(0.001);
                if dist_sq < 1e-6 {
                    // Deterministic symmetry breaker
                    let a = ((i * 31 + j * 17) as f32) * 0.7;
                    dx = a.cos() * 0.005;
                    dy = a.sin() * 0.005;
                }
                let force = repulse_k / dist;
                let fx = (dx / dist) * force;
                let fy = (dy / dist) * force;
                disp[i].0 += fx;
                disp[i].1 += fy;
                disp[j].0 -= fx;
                disp[j].1 -= fy;
            }
        }

        // Hooke spring attraction along edges
        for e in edges {
            let (u, v) = (e.from_idx, e.to_idx);
            if u >= n || v >= n || u == v {
                continue;
            }
            let dx = pos[u].0 - pos[v].0;
            let dy = pos[u].1 - pos[v].1;
            let dist = (dx * dx + dy * dy).sqrt().max(0.001);
            let force = (dist * dist * attract_k) * (0.45 + 0.15 * e.weight.min(2.0));
            let fx = (dx / dist) * force;
            let fy = (dy / dist) * force;
            disp[u].0 -= fx;
            disp[u].1 -= fy;
            disp[v].0 += fx;
            disp[v].1 += fy;
        }

        // Gentle sector gravity toward initial radial anchor + center gravity
        for i in 0..n {
            disp[i].0 += (anchor[i].0 - pos[i].0) * 0.16 + (0.5 - pos[i].0) * 0.04;
            disp[i].1 += (anchor[i].1 - pos[i].1) * 0.16 + (0.5 - pos[i].1) * 0.04;
        }

        let temp = 0.045 * (1.0 - iter as f32 / iterations as f32).max(0.06);
        for i in 0..n {
            let mag = (disp[i].0 * disp[i].0 + disp[i].1 * disp[i].1).sqrt();
            if mag > 1e-6 {
                let step = mag.min(temp);
                pos[i].0 = (pos[i].0 + (disp[i].0 / mag) * step).clamp(0.08, 0.92);
                pos[i].1 = (pos[i].1 + (disp[i].1 / mag) * step).clamp(0.08, 0.92);
            }
        }
    }

    // Final minimum-separation pass so nodes never visually collapse onto each other
    let min_sep = (0.58 / (n as f32).sqrt()).clamp(0.095, 0.15);
    for _ in 0..24 {
        let mut moved = false;
        for i in 0..n {
            for j in (i + 1)..n {
                let mut dx = pos[i].0 - pos[j].0;
                let mut dy = pos[i].1 - pos[j].1;
                let dist = (dx * dx + dy * dy).sqrt();
                if dist < min_sep {
                    if dist < 1e-5 {
                        dx = 0.01;
                        dy = 0.005;
                    }
                    let d = (dx * dx + dy * dy).sqrt().max(1e-5);
                    let push = (min_sep - d) * 0.52;
                    let px_d = (dx / d) * push;
                    let py_d = (dy / d) * push;
                    pos[i].0 = (pos[i].0 + px_d).clamp(0.08, 0.92);
                    pos[i].1 = (pos[i].1 + py_d).clamp(0.08, 0.92);
                    pos[j].0 = (pos[j].0 - px_d).clamp(0.08, 0.92);
                    pos[j].1 = (pos[j].1 - py_d).clamp(0.08, 0.92);
                    moved = true;
                }
            }
        }
        if !moved {
            break;
        }
    }

    for (i, node) in nodes.iter_mut().enumerate() {
        node.x = pos[i].0;
        node.y = pos[i].1;
    }
}

/// Computes the quadratic Bézier control point and midpoint `B(0.5)` in normalized
/// `[0.0, 1.0]` coordinates for an edge between `(x0, y0)` and `(x1, y1)`.
pub fn edge_bezier_geometry(
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    edge_id: usize,
) -> ((f32, f32), (f32, f32)) {
    let mx = (x0 + x1) * 0.5;
    let my = (y0 + y1) * 0.5;
    let dx = x1 - x0;
    let dy = y1 - y0;
    let len = (dx * dx + dy * dy).sqrt().max(1e-4);
    let nx = -dy / len;
    let ny = dx / len;
    let sign = if edge_id.is_multiple_of(2) {
        1.0
    } else {
        -1.0
    };
    let bow = (len * 0.16).clamp(0.018, 0.075) * sign;
    let cx = (mx + nx * bow).clamp(0.04, 0.96);
    let cy = (my + ny * bow).clamp(0.04, 0.96);
    // Midpoint on quadratic Bézier at t = 0.5: 0.25*P0 + 0.5*C + 0.25*P1
    let mid_x = 0.25 * x0 + 0.5 * cx + 0.25 * x1;
    let mid_y = 0.25 * y0 + 0.5 * cy + 0.25 * y1;
    ((cx, cy), (mid_x, mid_y))
}

fn eval_quad_bezier(p0: (f32, f32), c: (f32, f32), p1: (f32, f32), t: f32) -> (f32, f32) {
    let omt = 1.0 - t;
    let x = omt * omt * p0.0 + 2.0 * omt * t * c.0 + t * t * p1.0;
    let y = omt * omt * p0.1 + 2.0 * omt * t * c.1 + t * t * p1.1;
    (x, y)
}

fn point_to_segment_dist(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let vx = b.0 - a.0;
    let vy = b.1 - a.1;
    let wx = p.0 - a.0;
    let wy = p.1 - a.1;
    let len_sq = vx * vx + vy * vy;
    let t = if len_sq > 1e-8 {
        ((wx * vx + wy * vy) / len_sq).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let px_p = a.0 + t * vx;
    let py_p = a.1 + t * vy;
    ((p.0 - px_p).powi(2) + (p.1 - py_p).powi(2)).sqrt()
}

/// Hit-tests a normalized canvas point `(nx, ny)` against all visible edges,
/// returning the closest edge index within `max_dist` (in normalized canvas units).
pub fn hit_test_edge(
    graph: &ConstellationGraph,
    nx: f32,
    ny: f32,
    max_dist: f32,
    visible_filter: impl Fn(&ConstellationEdge) -> bool,
) -> Option<usize> {
    let mut best: Option<(usize, f32)> = None;
    for (edge_idx, edge) in graph.edges.iter().enumerate() {
        if !visible_filter(edge) {
            continue;
        }
        let (Some(a), Some(b)) = (graph.nodes.get(edge.from_idx), graph.nodes.get(edge.to_idx))
        else {
            continue;
        };
        let p0 = (a.x, a.y);
        let p1 = (b.x, b.y);
        let (ctrl, _) = edge_bezier_geometry(p0.0, p0.1, p1.0, p1.1, edge.id);

        // Sample 10 segments along the quadratic Bézier
        let mut prev = p0;
        let mut min_d = f32::MAX;
        for step in 1..=10 {
            let t = step as f32 / 10.0;
            let cur = eval_quad_bezier(p0, ctrl, p1, t);
            let d = point_to_segment_dist((nx, ny), prev, cur);
            if d < min_d {
                min_d = d;
            }
            prev = cur;
        }
        if min_d <= max_dist && best.is_none_or(|(_, bd)| min_d < bd) {
            best = Some((edge_idx, min_d));
        }
    }
    best.map(|(idx, _)| idx)
}

pub fn category_color(category: &str, t: &OmarchyTheme) -> Hsla {
    let palette = [
        t.blue,
        t.cyan,
        t.green,
        t.magenta,
        t.yellow,
        t.orange,
        t.accent,
        t.red,
    ];
    let mut hash: usize = 5381;
    for b in category.bytes() {
        hash = hash.wrapping_mul(33).wrapping_add(b as usize);
    }
    palette[hash % palette.len()]
}

// --- OmafeedsApp Integration & 120fps GPUI View ---

impl OmafeedsApp {
    pub fn rebuild_constellations(&mut self, cx: &mut Context<Self>) {
        let muted = &self.settings.mute_keywords;
        let articles = if let Ok(db) = self.storage.lock() {
            db.query_articles_filtered(
                &NavTarget::AllArticles,
                false,
                "",
                muted,
                SortOrder::NewestFirst,
                140,
            )
            .unwrap_or_default()
        } else {
            self.articles.clone()
        };

        let latest_edition = self
            .selected_digest_id
            .and_then(|id| self.digests.iter().find(|d| d.id == id))
            .or_else(|| self.digests.first())
            .and_then(|d| DailyBriefEdition::from_digest_content(&d.content));

        let window = self.constellations.window;
        let bridges = self.constellations.ai_bridges.clone();
        self.constellations.graph = build_constellation(
            &articles,
            latest_edition.as_ref(),
            &bridges,
            window,
            Utc::now(),
        );
        self.constellations.selected_node = None;
        self.constellations.selected_edge = None;
        self.constellations.hovered_node = None;
        self.constellations.hovered_edge = None;
        cx.notify();
    }

    pub fn set_constellation_window(&mut self, window: BriefWindow, cx: &mut Context<Self>) {
        if self.constellations.window != window {
            self.constellations.window = window;
            self.rebuild_constellations(cx);
        }
    }

    /// Public hook allowing sibling AI features to inject typed relationship bridges
    /// into the active Story Constellation.
    pub fn ingest_constellation_bridges(
        &mut self,
        bridges: Vec<ConstellationBridge>,
        cx: &mut Context<Self>,
    ) {
        self.constellations.ai_bridges = bridges;
        if self.nav == NavTarget::Constellations {
            self.rebuild_constellations(cx);
        }
    }

    fn hit_test_constellation_pointer(&self, position: Point<Pixels>) -> Option<usize> {
        let bounds = (*self.constellations.canvas_bounds.lock().ok()?)?;
        let bw: f32 = bounds.size.width.into();
        let bh: f32 = bounds.size.height.into();
        if bw <= 1.0 || bh <= 1.0 {
            return None;
        }
        let ox: f32 = bounds.origin.x.into();
        let oy: f32 = bounds.origin.y.into();
        let px_x: f32 = position.x.into();
        let px_y: f32 = position.y.into();
        let nx = (px_x - ox) / bw;
        let ny = (px_y - oy) / bh;
        if !(0.0..=1.0).contains(&nx) || !(0.0..=1.0).contains(&ny) {
            return None;
        }
        hit_test_edge(&self.constellations.graph, nx, ny, 0.022, |e| {
            self.constellations.edge_matches_filters(e)
        })
    }

    pub fn render_constellations_view(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = self.theme.clone();
        let graph = &self.constellations.graph;

        let visible_node_count = graph
            .nodes
            .iter()
            .filter(|n| self.constellations.node_matches_filters(n))
            .count();
        let visible_edge_count = graph
            .edges
            .iter()
            .filter(|e| self.constellations.edge_matches_filters(e))
            .count();

        let has_filters = self.constellations.category_filter.is_some()
            || self.constellations.domain_filter.is_some()
            || self.constellations.edge_kind_filter.is_some();

        // Determine active focus (hovered takes live preview precedence, pinned selection persists)
        let active_edge = self
            .constellations
            .hovered_edge
            .or(self.constellations.selected_edge);
        let active_node = if self.constellations.hovered_edge.is_some() {
            None
        } else {
            self.constellations
                .hovered_node
                .or(self.constellations.selected_node)
        };

        // Precompute highlighted neighborhood for calm dimming
        let mut highlighted_nodes: HashSet<usize> = HashSet::new();
        let mut highlighted_edges: HashSet<usize> = HashSet::new();
        if let Some(eidx) = active_edge
            && let Some(edge) = graph.edges.get(eidx)
        {
            highlighted_edges.insert(eidx);
            highlighted_nodes.insert(edge.from_idx);
            highlighted_nodes.insert(edge.to_idx);
        } else if let Some(nidx) = active_node {
            highlighted_nodes.insert(nidx);
            for (eidx, edge) in graph.edges.iter().enumerate() {
                if !self.constellations.edge_matches_filters(edge) {
                    continue;
                }
                if edge.from_idx == nidx || edge.to_idx == nidx {
                    highlighted_edges.insert(eidx);
                    highlighted_nodes.insert(edge.from_idx);
                    highlighted_nodes.insert(edge.to_idx);
                }
            }
        }
        let has_focus = !highlighted_nodes.is_empty();

        // Snapshot data for the GPU canvas paint closure
        struct PaintEdge {
            x0: f32,
            y0: f32,
            x1: f32,
            y1: f32,
            id: usize,
            color: Hsla,
            width: f32,
            emphasized: bool,
        }
        struct PaintNodeGlow {
            x: f32,
            y: f32,
            color: Hsla,
            radius: f32,
        }

        let mut paint_edges = Vec::with_capacity(graph.edges.len());
        for (eidx, edge) in graph.edges.iter().enumerate() {
            if !self.constellations.edge_matches_filters(edge) {
                continue;
            }
            let (Some(a), Some(b)) = (graph.nodes.get(edge.from_idx), graph.nodes.get(edge.to_idx))
            else {
                continue;
            };
            let emphasized = highlighted_edges.contains(&eidx);
            let alpha = if emphasized {
                0.92
            } else if has_focus {
                0.12
            } else {
                0.42
            };
            let width = if emphasized { 2.4 } else { 1.35 };
            paint_edges.push(PaintEdge {
                x0: a.x,
                y0: a.y,
                x1: b.x,
                y1: b.y,
                id: edge.id,
                color: edge.kind.color(&t).opacity(alpha),
                width,
                emphasized,
            });
        }

        let mut paint_glows = Vec::new();
        for (nidx, node) in graph.nodes.iter().enumerate() {
            if !self.constellations.node_matches_filters(node) {
                continue;
            }
            let is_sel = self.constellations.selected_node == Some(nidx);
            let is_hov = self.constellations.hovered_node == Some(nidx);
            let in_focus = highlighted_nodes.contains(&nidx);
            if is_sel || is_hov || in_focus {
                let c = category_color(&node.category, &t);
                paint_glows.push(PaintNodeGlow {
                    x: node.x,
                    y: node.y,
                    color: c.opacity(if is_sel || is_hov { 0.24 } else { 0.12 }),
                    radius: if is_sel || is_hov { 28.0 } else { 20.0 },
                });
            }
        }

        let bounds_slot = self.constellations.canvas_bounds.clone();
        let ring_color = t.border_subtle.opacity(if t.is_light { 0.22 } else { 0.18 });

        let graph_canvas = canvas(
            move |bounds, _window, _cx| {
                if let Ok(mut guard) = bounds_slot.lock() {
                    *guard = Some(bounds);
                }
                bounds
            },
            move |bounds, _prepaint, window, _cx| {
                let bw: f32 = bounds.size.width.into();
                let bh: f32 = bounds.size.height.into();
                if bw <= 4.0 || bh <= 4.0 {
                    return;
                }
                let ox: f32 = bounds.origin.x.into();
                let oy: f32 = bounds.origin.y.into();

                let to_pt = |nx: f32, ny: f32| point(px(ox + nx * bw), px(oy + ny * bh));

                // Calm concentric constellation guide rings
                let min_dim = bw.min(bh);
                for frac in [0.22f32, 0.36f32] {
                    let r = min_dim * frac;
                    let mut ring = PathBuilder::stroke(px(1.0));
                    let steps = 48;
                    for s in 0..=steps {
                        let a = (s as f32 / steps as f32) * std::f32::consts::TAU;
                        let p = point(
                            px(ox + bw * 0.5 + r * a.cos()),
                            px(oy + bh * 0.5 + r * a.sin()),
                        );
                        if s == 0 {
                            ring.move_to(p);
                        } else {
                            ring.line_to(p);
                        }
                    }
                    if let Ok(path) = ring.build() {
                        window.paint_path(path, ring_color);
                    }
                }

                // Soft glow halos around active/connected nodes
                for glow in &paint_glows {
                    let center = to_pt(glow.x, glow.y);
                    let r = glow.radius;
                    let qbounds = Bounds::new(
                        point(center.x - px(r), center.y - px(r)),
                        size(px(r * 2.0), px(r * 2.0)),
                    );
                    window.paint_quad(fill(qbounds, glow.color).corner_radii(px(r)));
                }

                // Quadratic Bézier edges + subtle directional arrowheads
                for pe in &paint_edges {
                    let p0 = to_pt(pe.x0, pe.y0);
                    let p1 = to_pt(pe.x1, pe.y1);
                    let ((cx_n, cy_n), _) =
                        edge_bezier_geometry(pe.x0, pe.y0, pe.x1, pe.y1, pe.id);
                    let ctrl = to_pt(cx_n, cy_n);

                    let mut builder = PathBuilder::stroke(px(pe.width));
                    builder.move_to(p0);
                    builder.curve_to(p1, ctrl);
                    if let Ok(path) = builder.build() {
                        window.paint_path(path, pe.color);
                    }

                    // Directional chevron at t = 0.62 along the curve
                    let tip_n = eval_quad_bezier((pe.x0, pe.y0), (cx_n, cy_n), (pe.x1, pe.y1), 0.64);
                    let tail_n =
                        eval_quad_bezier((pe.x0, pe.y0), (cx_n, cy_n), (pe.x1, pe.y1), 0.58);
                    let tip = to_pt(tip_n.0, tip_n.1);
                    let tail = to_pt(tail_n.0, tail_n.1);
                    let vx: f32 = (tip.x - tail.x).into();
                    let vy: f32 = (tip.y - tail.y).into();
                    let vlen = (vx * vx + vy * vy).sqrt().max(0.001);
                    let ux = vx / vlen;
                    let uy = vy / vlen;
                    let arrow_len = if pe.emphasized { 7.5 } else { 5.5 };
                    let arrow_w = if pe.emphasized { 4.2 } else { 3.0 };
                    let left_pt = point(
                        tip.x - px(ux * arrow_len - uy * arrow_w),
                        tip.y - px(uy * arrow_len + ux * arrow_w),
                    );
                    let right_pt = point(
                        tip.x - px(ux * arrow_len + uy * arrow_w),
                        tip.y - px(uy * arrow_len - ux * arrow_w),
                    );
                    let mut arrow = PathBuilder::stroke(px(pe.width));
                    arrow.move_to(left_pt);
                    arrow.line_to(tip);
                    arrow.line_to(right_pt);
                    if let Ok(path) = arrow.build() {
                        window.paint_path(path, pe.color);
                    }
                }
            },
        )
        .size_full();

        // Build interactive edge midpoint pills
        let mut edge_pills = Vec::new();
        for (eidx, edge) in graph.edges.iter().enumerate() {
            if !self.constellations.edge_matches_filters(edge) {
                continue;
            }
            let (Some(a), Some(b)) = (graph.nodes.get(edge.from_idx), graph.nodes.get(edge.to_idx))
            else {
                continue;
            };
            let (_, (mx, my)) = edge_bezier_geometry(a.x, a.y, b.x, b.y, edge.id);
            let is_active = active_edge == Some(eidx);
            let is_highlighted = highlighted_edges.contains(&eidx);
            let ec = edge.kind.color(&t);
            let dimmed = has_focus && !is_highlighted;

            edge_pills.push(
                div()
                    .absolute()
                    .left(relative(mx))
                    .top(relative(my))
                    .child(
                        div()
                            .id(("const-edge-pill", eidx))
                            .cursor_pointer()
                            .ml(px(-10.0))
                            .mt(px(-10.0))
                            .w(px(20.0))
                            .h(px(20.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_full()
                            .bg(if is_active {
                                ec
                            } else {
                                t.bg_elevated.opacity(if dimmed { 0.35 } else { 0.92 })
                            })
                            .border_1()
                            .border_color(ec.opacity(if is_active { 1.0 } else if dimmed { 0.2 } else { 0.65 }))
                            .text_size(px(10.0))
                            .text_color(if is_active { t.accent_fg } else { ec })
                            .opacity(if dimmed { 0.3 } else { 1.0 })
                            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                                if *hovered {
                                    this.constellations.hovered_edge = Some(eidx);
                                } else if this.constellations.hovered_edge == Some(eidx) {
                                    this.constellations.hovered_edge = None;
                                }
                                cx.notify();
                            }))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.constellations.selected_edge =
                                    if this.constellations.selected_edge == Some(eidx) {
                                        None
                                    } else {
                                        Some(eidx)
                                    };
                                this.constellations.selected_node = None;
                                cx.notify();
                            }))
                            .child(edge.kind.glyph()),
                    ),
            );
        }

        // Build interactive positioned story nodes
        let mut node_elements = Vec::new();
        for (nidx, node) in graph.nodes.iter().enumerate() {
            if !self.constellations.node_matches_filters(node) {
                continue;
            }
            let cat_col = category_color(&node.category, &t);
            let is_selected = self.constellations.selected_node == Some(nidx);
            let is_hovered = self.constellations.hovered_node == Some(nidx);
            let is_connected = highlighted_nodes.contains(&nidx);
            let dimmed = has_focus && !is_connected;
            let short_title = truncate_clean(&node.title, 28);
            let dot_size = if node.brief_cluster.is_some() { 13.0 } else { 10.0 };

            node_elements.push(
                div()
                    .absolute()
                    .left(relative(node.x))
                    .top(relative(node.y))
                    .child(
                        div()
                            .id(("const-node", nidx))
                            .cursor_pointer()
                            .ml(px(-72.0))
                            .mt(px(-15.0))
                            .w(px(144.0))
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap_1()
                            .opacity(if dimmed { 0.28 } else { 1.0 })
                            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                                if *hovered {
                                    this.constellations.hovered_node = Some(nidx);
                                    this.constellations.hovered_edge = None;
                                } else if this.constellations.hovered_node == Some(nidx) {
                                    this.constellations.hovered_node = None;
                                }
                                cx.notify();
                            }))
                            .on_click(cx.listener(move |this, ev: &gpui::ClickEvent, _, cx| {
                                cx.stop_propagation();
                                if ev.click_count() >= 2
                                    && let Some(n) = this.constellations.graph.nodes.get(nidx)
                                {
                                    let aid = n.article_id;
                                    this.open_article_in_reader(aid, cx);
                                    return;
                                }
                                this.constellations.selected_node = Some(nidx);
                                this.constellations.selected_edge = None;
                                cx.notify();
                            }))
                            .child(
                                // Star dot
                                div()
                                    .w(px(dot_size))
                                    .h(px(dot_size))
                                    .rounded_full()
                                    .bg(cat_col)
                                    .border_2()
                                    .border_color(if is_selected || is_hovered {
                                        t.fg_bright
                                    } else {
                                        t.bg
                                    }),
                            )
                            .child(
                                // Compact headline pill
                                div()
                                    .max_w(px(144.0))
                                    .px_2()
                                    .py_0p5()
                                    .rounded(t.small_radius())
                                    .bg(if is_selected {
                                        t.selection
                                    } else if is_hovered {
                                        t.bg_elevated
                                    } else {
                                        t.bg_dark.opacity(0.88)
                                    })
                                    .border_1()
                                    .border_color(if is_selected {
                                        cat_col
                                    } else if is_hovered {
                                        cat_col.opacity(0.75)
                                    } else {
                                        t.border_subtle
                                    })
                                    .text_size(px(11.0))
                                    .line_height(px(14.0))
                                    .text_color(if is_selected || is_hovered {
                                        t.fg_bright
                                    } else if node.is_read {
                                        t.fg_muted
                                    } else {
                                        t.fg
                                    })
                                    .when(!node.is_read, |d| {
                                        d.font_weight(gpui::FontWeight::MEDIUM)
                                    })
                                    .truncate()
                                    .child(short_title),
                            ),
                    ),
            );
        }

        // Top filter pills: Categories
        let mut cat_pills = div().flex().items_center().gap_1p5().flex_wrap();
        let all_cats_active = self.constellations.category_filter.is_none();
        cat_pills = cat_pills.child(
            div()
                .id("const-cat-all")
                .cursor_pointer()
                .px_2()
                .py_0p5()
                .rounded(t.small_radius())
                .text_xs()
                .bg(if all_cats_active {
                    t.accent_soft
                } else {
                    t.bg_elevated
                })
                .text_color(if all_cats_active {
                    t.accent
                } else {
                    t.fg_muted
                })
                .hover(|s| s.bg(t.surface_hover))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.constellations.category_filter = None;
                    cx.notify();
                }))
                .child("All Categories"),
        );
        for cat in &graph.categories {
            let active = self.constellations.category_filter.as_deref() == Some(cat.as_str());
            let cat_col = category_color(cat, &t);
            let cat_clone = cat.clone();
            cat_pills = cat_pills.child(
                div()
                    .id(SharedString::from(format!("const-cat-{cat}")))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .px_2()
                    .py_0p5()
                    .rounded(t.small_radius())
                    .text_xs()
                    .bg(if active {
                        cat_col.opacity(0.18)
                    } else {
                        t.bg_elevated
                    })
                    .border_1()
                    .border_color(if active {
                        cat_col
                    } else {
                        gpui::transparent_black()
                    })
                    .text_color(if active { t.fg_bright } else { t.fg_muted })
                    .hover(|s| s.bg(t.surface_hover))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.constellations.category_filter =
                            if this.constellations.category_filter.as_deref()
                                == Some(cat_clone.as_str())
                            {
                                None
                            } else {
                                Some(cat_clone.clone())
                            };
                        cx.notify();
                    }))
                    .child(div().w(px(7.0)).h(px(7.0)).rounded_full().bg(cat_col))
                    .child(cat.clone()),
            );
        }

        // Edge type legend / filter bar
        let mut edge_filter_bar = div().flex().items_center().gap_1p5().flex_wrap();
        for kind in EdgeKind::all() {
            let active = self.constellations.edge_kind_filter == Some(kind);
            let ec = kind.color(&t);
            let count = graph
                .edges
                .iter()
                .filter(|e| {
                    e.kind == kind
                        && graph
                            .nodes
                            .get(e.from_idx)
                            .is_some_and(|n| self.constellations.node_matches_filters(n))
                        && graph
                            .nodes
                            .get(e.to_idx)
                            .is_some_and(|n| self.constellations.node_matches_filters(n))
                })
                .count();
            edge_filter_bar = edge_filter_bar.child(
                div()
                    .id(SharedString::from(format!("const-edge-kind-{}", kind.label())))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .gap_1()
                    .px_2()
                    .py_0p5()
                    .rounded(t.small_radius())
                    .text_xs()
                    .bg(if active {
                        ec.opacity(0.18)
                    } else {
                        t.bg_elevated
                    })
                    .border_1()
                    .border_color(if active {
                        ec
                    } else {
                        gpui::transparent_black()
                    })
                    .text_color(if active { t.fg_bright } else { t.fg_muted })
                    .hover(|s| s.bg(t.surface_hover))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.constellations.edge_kind_filter =
                            if this.constellations.edge_kind_filter == Some(kind) {
                                None
                            } else {
                                Some(kind)
                            };
                        cx.notify();
                    }))
                    .child(div().text_color(ec).child(kind.glyph()))
                    .child(format!("{} ({count})", kind.label())),
            );
        }

        // Domain filter bar (compact top domains)
        let mut domain_pills = div().flex().items_center().gap_1().flex_wrap();
        if graph.domains.len() > 1 {
            domain_pills = domain_pills.child(
                div()
                    .text_xs()
                    .text_color(t.fg_subtle)
                    .pr_1()
                    .child("Domains:"),
            );
            for dom in graph.domains.iter().take(6) {
                let active = self.constellations.domain_filter.as_deref() == Some(dom.as_str());
                let dom_clone = dom.clone();
                domain_pills = domain_pills.child(
                    div()
                        .id(SharedString::from(format!("const-dom-{dom}")))
                        .cursor_pointer()
                        .px_1p5()
                        .py_0p5()
                        .rounded(t.small_radius())
                        .text_xs()
                        .bg(if active {
                            t.accent_soft
                        } else {
                            gpui::transparent_black()
                        })
                        .text_color(if active { t.accent } else { t.fg_subtle })
                        .hover(|s| s.bg(t.surface_hover).text_color(t.fg))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.constellations.domain_filter =
                                if this.constellations.domain_filter.as_deref()
                                    == Some(dom_clone.as_str())
                                {
                                    None
                                } else {
                                    Some(dom_clone.clone())
                                };
                            cx.notify();
                        }))
                        .child(dom.clone()),
                );
            }
        }

        let inspector = self.render_constellation_inspector(active_node, active_edge, cx);

        div()
            .id("constellations-root")
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.0))
            .h_full()
            .bg(t.bg)
            // Header bar
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .px_5()
                    .py_3()
                    .bg(t.bg_dark)
                    .border_b_1()
                    .border_color(t.border_subtle)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2p5()
                                    .child(
                                        div()
                                            .text_base()
                                            .font_weight(gpui::FontWeight::BOLD)
                                            .text_color(t.fg_bright)
                                            .child("✧ Story Constellations"),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .px_2()
                                            .py_0p5()
                                            .rounded(t.small_radius())
                                            .bg(t.bg_elevated)
                                            .text_color(t.fg_muted)
                                            .child(format!(
                                                "{visible_node_count} stories · {visible_edge_count} links"
                                            )),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1p5()
                                    .children(BriefWindow::all().into_iter().map(|w| {
                                        let active = self.constellations.window == w;
                                        div()
                                            .id(SharedString::from(format!(
                                                "const-win-{}",
                                                w.as_db_str()
                                            )))
                                            .cursor_pointer()
                                            .px_2p5()
                                            .py_1()
                                            .rounded(t.small_radius())
                                            .text_xs()
                                            .bg(if active {
                                                t.accent
                                            } else {
                                                t.bg_elevated
                                            })
                                            .text_color(if active {
                                                t.accent_fg
                                            } else {
                                                t.fg_muted
                                            })
                                            .when(active, |d| {
                                                d.font_weight(gpui::FontWeight::SEMIBOLD)
                                            })
                                            .hover(|s| {
                                                s.bg(if active {
                                                    t.accent
                                                } else {
                                                    t.surface_hover
                                                })
                                            })
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.set_constellation_window(w, cx);
                                            }))
                                            .child(w.short_label())
                                    }))
                                    .when(has_filters, |el| {
                                        el.child(
                                            div()
                                                .id("const-reset-filters")
                                                .cursor_pointer()
                                                .px_2()
                                                .py_1()
                                                .rounded(t.small_radius())
                                                .bg(t.bg_elevated)
                                                .text_xs()
                                                .text_color(t.fg_muted)
                                                .hover(|s| {
                                                    s.bg(t.surface_hover).text_color(t.fg_bright)
                                                })
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.constellations.reset_filters();
                                                    cx.notify();
                                                }))
                                                .child("Reset"),
                                        )
                                    })
                                    .child(
                                        div()
                                            .id("const-rebuild")
                                            .cursor_pointer()
                                            .px_2()
                                            .py_1()
                                            .rounded(t.small_radius())
                                            .bg(t.bg_elevated)
                                            .text_xs()
                                            .text_color(t.fg_muted)
                                            .hover(|s| {
                                                s.bg(t.surface_hover).text_color(t.fg_bright)
                                            })
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.rebuild_constellations(cx);
                                            }))
                                            .child("↻ Map"),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .flex_wrap()
                            .child(cat_pills)
                            .child(edge_filter_bar),
                    )
                    .when(graph.domains.len() > 1, |el| el.child(domain_pills)),
            )
            // Main split stage: interactive canvas + calm inspector
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h(px(0.0))
                    .min_w(px(0.0))
                    .child(if graph.nodes.is_empty() {
                        div()
                            .flex_1()
                            .h_full()
                            .flex()
                            .flex_col()
                            .items_center()
                            .justify_center()
                            .gap_2()
                            .p_8()
                            .child(div().text_2xl().text_color(t.fg_subtle).child("✧"))
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.fg_bright)
                                    .child("No stories in this constellation yet"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(t.fg_muted)
                                    .child("Refresh your feeds (R) to map relationships across today's stories."),
                            )
                            .into_any_element()
                    } else {
                        div()
                            .id("constellations-stage")
                            .relative()
                            .flex_1()
                            .min_w(px(0.0))
                            .h_full()
                            .overflow_hidden()
                            .bg(t.bg_darker.opacity(0.45))
                            .on_mouse_move(cx.listener(
                                |this, ev: &MouseMoveEvent, _, cx| {
                                    if this.constellations.hovered_node.is_some() {
                                        return;
                                    }
                                    let hit = this.hit_test_constellation_pointer(ev.position);
                                    if hit != this.constellations.hovered_edge {
                                        this.constellations.hovered_edge = hit;
                                        cx.notify();
                                    }
                                },
                            ))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, ev: &MouseDownEvent, _, cx| {
                                    if let Some(edge_idx) =
                                        this.hit_test_constellation_pointer(ev.position)
                                    {
                                        this.constellations.selected_edge = Some(edge_idx);
                                        this.constellations.selected_node = None;
                                    } else {
                                        this.constellations.selected_node = None;
                                        this.constellations.selected_edge = None;
                                    }
                                    cx.notify();
                                }),
                            )
                            .child(graph_canvas)
                            .children(edge_pills)
                            .children(node_elements)
                            .into_any_element()
                    })
                    .child(inspector),
            )
    }

    fn render_constellation_inspector(
        &self,
        active_node: Option<usize>,
        active_edge: Option<usize>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let t = self.theme.clone();
        let graph = &self.constellations.graph;

        let body = if let Some(eidx) = active_edge
            && let Some(edge) = graph.edges.get(eidx)
            && let (Some(from), Some(to)) = (
                graph.nodes.get(edge.from_idx),
                graph.nodes.get(edge.to_idx),
            ) {
            let ec = edge.kind.color(&t);
            let from_id = from.article_id;
            let to_id = to.article_id;
            let from_idx = edge.from_idx;
            let to_idx = edge.to_idx;
            let pinned = self.constellations.selected_edge == Some(eidx);

            div()
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1p5()
                                .px_2()
                                .py_0p5()
                                .rounded(t.small_radius())
                                .bg(ec.opacity(0.18))
                                .border_1()
                                .border_color(ec.opacity(0.6))
                                .text_xs()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(ec)
                                .child(format!("{} {}", edge.kind.glyph(), edge.kind.label())),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(t.fg_subtle)
                                .child(if pinned { "Pinned · Esc" } else { "Preview" }),
                        ),
                )
                .child(
                    div()
                        .text_xs()
                        .line_height(px(18.0))
                        .text_color(t.fg)
                        .child(edge.explanation.clone()),
                )
                .when(!edge.shared_topics.is_empty(), |el| {
                    el.child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_1()
                            .children(edge.shared_topics.iter().take(6).map(|tok| {
                                div()
                                    .px_1p5()
                                    .py_0p5()
                                    .rounded(t.small_radius())
                                    .bg(t.bg_elevated)
                                    .text_xs()
                                    .text_color(t.fg_muted)
                                    .child(format!("#{tok}"))
                            })),
                    )
                })
                .child(
                    div()
                        .text_xs()
                        .text_color(t.fg_subtle)
                        .child(format!("Source: {}", edge.source.label())),
                )
                // From story card
                .child(
                    div()
                        .id("const-edge-from-card")
                        .cursor_pointer()
                        .p_2p5()
                        .rounded(t.small_radius())
                        .bg(t.bg_elevated)
                        .border_1()
                        .border_color(t.border_subtle)
                        .hover(|s| s.bg(t.surface_hover))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.constellations.selected_node = Some(from_idx);
                            this.constellations.selected_edge = None;
                            cx.notify();
                        }))
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .text_xs()
                                .text_color(t.fg_subtle)
                                .child(format!("FROM · {} · {}", from.feed_title, from.relative_time)),
                        )
                        .child(
                            div()
                                .text_xs()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(t.fg_bright)
                                .child(from.title.clone()),
                        ),
                )
                // To story card
                .child(
                    div()
                        .id("const-edge-to-card")
                        .cursor_pointer()
                        .p_2p5()
                        .rounded(t.small_radius())
                        .bg(t.bg_elevated)
                        .border_1()
                        .border_color(t.border_subtle)
                        .hover(|s| s.bg(t.surface_hover))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.constellations.selected_node = Some(to_idx);
                            this.constellations.selected_edge = None;
                            cx.notify();
                        }))
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .text_xs()
                                .text_color(t.fg_subtle)
                                .child(format!("TO · {} · {}", to.feed_title, to.relative_time)),
                        )
                        .child(
                            div()
                                .text_xs()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(t.fg_bright)
                                .child(to.title.clone()),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .child(
                            div()
                                .id("const-open-from-reader")
                                .cursor_pointer()
                                .flex_1()
                                .px_2()
                                .py_1p5()
                                .rounded(t.small_radius())
                                .bg(t.accent_soft)
                                .text_xs()
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(t.accent)
                                .hover(|s| s.opacity(0.9))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.open_article_in_reader(from_id, cx);
                                }))
                                .child("Read Source →"),
                        )
                        .child(
                            div()
                                .id("const-open-to-reader")
                                .cursor_pointer()
                                .flex_1()
                                .px_2()
                                .py_1p5()
                                .rounded(t.small_radius())
                                .bg(t.bg_elevated)
                                .text_xs()
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(t.fg)
                                .hover(|s| s.bg(t.surface_hover))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.open_article_in_reader(to_id, cx);
                                }))
                                .child("Read Target →"),
                        ),
                )
                .into_any_element()
        } else if let Some(nidx) = active_node
            && let Some(node) = graph.nodes.get(nidx)
        {
            let cat_col = category_color(&node.category, &t);
            let article_id = node.article_id;
            let url = node.url.clone();

            let connected: Vec<(usize, usize, EdgeKind)> = graph
                .edges
                .iter()
                .enumerate()
                .filter_map(|(eidx, e)| {
                    if !self.constellations.edge_matches_filters(e) {
                        return None;
                    }
                    if e.from_idx == nidx {
                        Some((eidx, e.to_idx, e.kind))
                    } else if e.to_idx == nidx {
                        Some((eidx, e.from_idx, e.kind))
                    } else {
                        None
                    }
                })
                .collect();

            div()
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1p5()
                                .px_2()
                                .py_0p5()
                                .rounded(t.small_radius())
                                .bg(cat_col.opacity(0.18))
                                .text_xs()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(cat_col)
                                .child(node.category.clone()),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(t.fg_subtle)
                                .child(node.relative_time.clone()),
                        ),
                )
                .child(
                    div()
                        .text_sm()
                        .font_weight(gpui::FontWeight::BOLD)
                        .line_height(px(20.0))
                        .text_color(t.fg_bright)
                        .child(node.title.clone()),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(t.fg_muted)
                        .child(format!("{} · {}", node.feed_title, node.domain)),
                )
                .when_some(node.brief_cluster.clone(), |el, cluster| {
                    el.child(
                        div()
                            .text_xs()
                            .px_2()
                            .py_0p5()
                            .rounded(t.small_radius())
                            .bg(t.magenta.opacity(0.14))
                            .text_color(t.magenta)
                            .child(format!("✦ Daily Brief · {cluster}")),
                    )
                })
                .child(
                    div()
                        .text_xs()
                        .line_height(px(18.0))
                        .text_color(t.fg)
                        .child(
                            node.ai_summary
                                .clone()
                                .unwrap_or_else(|| node.excerpt.clone()),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .id("const-node-open-reader")
                                .cursor_pointer()
                                .flex_1()
                                .px_3()
                                .py_1p5()
                                .rounded(t.small_radius())
                                .bg(t.accent)
                                .text_xs()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(t.accent_fg)
                                .hover(|s| s.opacity(0.9))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.open_article_in_reader(article_id, cx);
                                }))
                                .child("Open in Reader"),
                        )
                        .child(
                            div()
                                .id("const-node-open-browser")
                                .cursor_pointer()
                                .px_2p5()
                                .py_1p5()
                                .rounded(t.small_radius())
                                .bg(t.bg_elevated)
                                .text_xs()
                                .text_color(t.fg)
                                .hover(|s| s.bg(t.surface_hover))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.open_article_in_browser(&url, cx);
                                }))
                                .child("↗"),
                        ),
                )
                .when(!connected.is_empty(), |el| {
                    el.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1p5()
                            .pt_2()
                            .border_t_1()
                            .border_color(t.border_subtle)
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.fg_subtle)
                                    .child(format!("CONNECTED STORIES ({})", connected.len())),
                            )
                            .children(connected.into_iter().filter_map(|(eidx, other_idx, kind)| {
                                let other = graph.nodes.get(other_idx)?;
                                let ec = kind.color(&t);
                                Some(
                                    div()
                                        .id(("const-conn-item", eidx))
                                        .cursor_pointer()
                                        .p_2()
                                        .rounded(t.small_radius())
                                        .bg(t.bg_elevated)
                                        .hover(|s| s.bg(t.surface_hover))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.constellations.selected_edge = Some(eidx);
                                            this.constellations.selected_node = None;
                                            cx.notify();
                                        }))
                                        .flex()
                                        .flex_col()
                                        .gap_0p5()
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(ec)
                                                .child(format!(
                                                    "{} {} · {}",
                                                    kind.glyph(),
                                                    kind.label(),
                                                    other.feed_title
                                                )),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(t.fg)
                                                .truncate()
                                                .child(other.title.clone()),
                                        ),
                                )
                            })),
                    )
                })
                .into_any_element()
        } else {
            // Calm idle overview
            div()
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    div()
                        .text_xs()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(t.fg_subtle)
                        .child("RELATIONSHIP MAP"),
                )
                .child(
                    div()
                        .text_xs()
                        .line_height(px(18.0))
                        .text_color(t.fg_muted)
                        .child("Hover or click any edge to inspect why two stories connect. Click a node to preview, or double-click to open directly in the reader."),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1p5()
                        .pt_2()
                        .border_t_1()
                        .border_color(t.border_subtle)
                        .children(EdgeKind::all().into_iter().map(|kind| {
                            let ec = kind.color(&t);
                            let count = graph.edges.iter().filter(|e| e.kind == kind).count();
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .text_xs()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_1p5()
                                        .child(div().text_color(ec).child(kind.glyph()))
                                        .child(div().text_color(t.fg).child(kind.label())),
                                )
                                .child(div().text_color(t.fg_muted).child(format!("{count}")))
                        })),
                )
                .into_any_element()
        };

        div()
            .id("constellations-inspector")
            .w(px(310.0))
            .flex_shrink_0()
            .h_full()
            .bg(t.bg_dark)
            .border_l_1()
            .border_color(t.border_subtle)
            .overflow_y_scroll()
            .track_scroll(&self.constellations.inspector_scroll)
            .p_4()
            .child(body)
    }
}
