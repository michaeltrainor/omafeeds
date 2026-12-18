use std::process::Command;

use crate::models::{Article, BriefStory, DailyBriefEdition};

/// Normalizes a user-entered mute keyword or watchlist topic by trimming and
/// collapsing internal whitespace. Returns `None` if empty.
pub fn normalize_rule(raw: &str) -> Option<String> {
    let normalized: String = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if normalized.is_empty() {
        None
    } else {
        Some(normalized)
    }
}

/// Inserts a normalized rule into `list` if not already present (case-insensitive).
/// Returns `true` if a new rule was added.
pub fn add_rule(list: &mut Vec<String>, raw: &str) -> bool {
    let Some(norm) = normalize_rule(raw) else {
        return false;
    };
    let lower = norm.to_lowercase();
    if list.iter().any(|existing| existing.to_lowercase() == lower) {
        return false;
    }
    list.push(norm);
    true
}

/// Removes a rule matching `rule` case-insensitively from `list`.
/// Returns `true` if at least one entry was removed.
pub fn remove_rule(list: &mut Vec<String>, rule: &str) -> bool {
    let target = rule.trim().to_lowercase();
    let before = list.len();
    list.retain(|existing| existing.to_lowercase() != target);
    list.len() != before
}

/// Case-insensitive keyword matching with word-boundary protection:
/// - Short alphanumeric tokens (`<= 3` chars like `"ai"`, `"llm"`, `"nft"`) require
///   both left and right boundaries so `"ai"` doesn't match `"said"` or `"rain"`.
/// - Longer single-word alphanumeric tokens (like `"rust"`, `"crypto"`, `"iran"`)
///   require a left word boundary so `"crypto"` still matches `"Cryptocurrency"`,
///   while `"rust"` does not match `"trust"` or `"frustrated"`.
pub fn matches_keyword(haystack: &str, keyword: &str) -> bool {
    let Some(norm_kw) = normalize_rule(keyword) else {
        return false;
    };
    let hay = haystack.to_lowercase();
    let needle = norm_kw.to_lowercase();

    let all_alnum = needle.chars().all(|c| c.is_alphanumeric());
    if !all_alnum {
        return hay.contains(&needle);
    }
    let require_right_boundary = needle.chars().count() <= 3;

    let mut search_start = 0;
    while let Some(rel_idx) = hay[search_start..].find(&needle) {
        let start = search_start + rel_idx;
        let end = start + needle.len();
        let left_ok = hay[..start]
            .chars()
            .next_back()
            .is_none_or(|c| !c.is_alphanumeric());
        let right_ok = !require_right_boundary
            || hay[end..]
                .chars()
                .next()
                .is_none_or(|c| !c.is_alphanumeric());
        if left_ok && right_ok {
            return true;
        }
        search_start = start + needle.chars().next().map_or(1, char::len_utf8);
    }
    false
}

/// Returns `true` if `article` matches any configured mute keyword.
pub fn is_article_muted(article: &Article, mute_keywords: &[String]) -> bool {
    if mute_keywords.is_empty() {
        return false;
    }
    let author = article.author.as_deref().unwrap_or("");
    mute_keywords.iter().any(|kw| {
        matches_keyword(&article.title, kw)
            || matches_keyword(&article.summary, kw)
            || matches_keyword(&article.feed_title, kw)
            || matches_keyword(&article.feed_category, kw)
            || matches_keyword(author, kw)
    })
}

/// Returns all watchlist topics matching `article`, preserving rule order and user casing.
/// Always returns empty if `article` is muted (mute takes precedence over watchlist).
pub fn matched_watchlist_topics(
    article: &Article,
    watchlist_topics: &[String],
    mute_keywords: &[String],
) -> Vec<String> {
    if watchlist_topics.is_empty() || is_article_muted(article, mute_keywords) {
        return Vec::new();
    }
    let author = article.author.as_deref().unwrap_or("");
    let mut hits = Vec::new();
    for topic in watchlist_topics {
        if matches_keyword(&article.title, topic)
            || matches_keyword(&article.summary, topic)
            || matches_keyword(&article.feed_category, topic)
            || matches_keyword(&article.feed_title, topic)
            || matches_keyword(author, topic)
        {
            hits.push(topic.clone());
        }
    }
    hits
}

/// Returns `true` if a Daily Brief story matches any mute keyword.
pub fn is_brief_story_muted(story: &BriefStory, mute_keywords: &[String]) -> bool {
    if mute_keywords.is_empty() {
        return false;
    }
    mute_keywords.iter().any(|kw| {
        matches_keyword(&story.headline, kw)
            || matches_keyword(&story.summary, kw)
            || matches_keyword(&story.why_it_matters, kw)
            || matches_keyword(&story.source_name, kw)
            || matches_keyword(&story.category, kw)
    })
}

fn filter_brief_story(story: &BriefStory, mute_keywords: &[String]) -> Option<BriefStory> {
    if is_brief_story_muted(story, mute_keywords) {
        return None;
    }
    let mut cleaned = story.clone();
    cleaned.also_covered_by.retain(|cov| {
        !mute_keywords.iter().any(|kw| {
            matches_keyword(&cov.title, kw) || matches_keyword(&cov.source_name, kw)
        })
    });
    Some(cleaned)
}

/// Filters muted stories out of a structured `DailyBriefEdition` so adding a mute rule
/// immediately hides matching stories without regenerating the edition.
pub fn filter_daily_brief_edition(
    edition: &DailyBriefEdition,
    mute_keywords: &[String],
) -> DailyBriefEdition {
    if mute_keywords.is_empty() {
        return edition.clone();
    }

    let mut top_stories: Vec<BriefStory> = edition
        .top_stories
        .iter()
        .filter_map(|s| filter_brief_story(s, mute_keywords))
        .collect();

    let lead_story = edition
        .lead_story
        .as_ref()
        .and_then(|lead| filter_brief_story(lead, mute_keywords))
        .or_else(|| {
            if !top_stories.is_empty() {
                Some(top_stories.remove(0))
            } else {
                None
            }
        });

    let sections = edition
        .sections
        .iter()
        .filter_map(|sec| {
            let stories: Vec<BriefStory> = sec
                .stories
                .iter()
                .filter_map(|s| filter_brief_story(s, mute_keywords))
                .collect();
            if stories.is_empty() {
                None
            } else {
                let mut s = sec.clone();
                s.stories = stories;
                Some(s)
            }
        })
        .collect();

    let deep_reads = edition
        .deep_reads
        .iter()
        .filter_map(|s| filter_brief_story(s, mute_keywords))
        .collect();

    DailyBriefEdition {
        masthead: edition.masthead.clone(),
        edition_summary: edition.edition_summary.clone(),
        lead_story,
        top_stories,
        sections,
        deep_reads,
        duplicates_filtered: edition.duplicates_filtered,
        total_articles_considered: edition.total_articles_considered,
        scope: edition.scope.clone(),
        window: edition.window,
    }
}

/// Formats desktop notification `(summary, body)` payloads for newly synced watchlist matches.
/// Sends individual alerts for 1..=3 matches and a single batched digest for 4+ matches.
pub fn build_watchlist_notifications(matches: &[(&Article, Vec<String>)]) -> Vec<(String, String)> {
    if matches.is_empty() {
        return Vec::new();
    }
    if matches.len() <= 3 {
        return matches
            .iter()
            .map(|(article, topics)| {
                let topic_label = topics.join(", ");
                let summary = format!("Omafeeds · ★ {topic_label}");
                let body = format!("{} — {}", article.feed_title, article.title);
                (summary, body)
            })
            .collect();
    }

    let count = matches.len();
    let summary = format!("Omafeeds Watchlist · {count} new stories");
    let mut lines: Vec<String> = matches
        .iter()
        .take(3)
        .map(|(article, topics)| {
            let tag = topics.first().map(String::as_str).unwrap_or("Watchlist");
            format!("[{tag}] {} — {}", article.feed_title, article.title)
        })
        .collect();
    if count > 3 {
        lines.push(format!("…and {} more matching stories", count - 3));
    }
    vec![(summary, lines.join("\n"))]
}

/// Dispatches desktop notifications via `notify-send` for newly synced watchlist matches.
/// Gracefully no-ops if `notify-send` is unavailable.
pub fn dispatch_watchlist_notifications(matches: &[(&Article, Vec<String>)]) {
    let payloads = build_watchlist_notifications(matches);
    for (summary, body) in payloads {
        match Command::new("notify-send")
            .args(["--app-name=Omafeeds", &summary, &body])
            .status()
        {
            Ok(status) if !status.success() => {
                log::debug!("notify-send exited with status {status}");
            }
            Err(err) => {
                log::debug!("notify-send unavailable: {err}");
                break;
            }
            _ => {}
        }
    }
}
