use std::collections::{BTreeMap, HashSet};

use gpui::{Context, Focusable, SharedString, Window, div, prelude::*, px};

use crate::agent::discover_agents;
use crate::models::{
    AgentInfo, AiActionKind, Article, CatalogEntry, Feed, NavTarget, PresentationMode, SmartCounts,
    SortOrder, truncate_clean,
};
use crate::ui::app::{
    ActiveModal, OmafeedsApp, PaletteClose, PaletteConfirm, PaletteDown, PaletteUp,
    ToggleCommandPalette,
};

pub const PALETTE_MAX_RESULTS: usize = 50;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaletteKind {
    Action,
    Navigation,
    Feed,
    Category,
    Article,
    Catalog,
}

impl PaletteKind {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Action => "Action",
            Self::Navigation => "View",
            Self::Feed => "Feed",
            Self::Category => "Category",
            Self::Article => "Article",
            Self::Catalog => "Catalog",
        }
    }

    pub fn icon(&self) -> &'static str {
        match self {
            Self::Action => "⌘",
            Self::Navigation => "◎",
            Self::Feed => "◉",
            Self::Category => "▸",
            Self::Article => "¶",
            Self::Catalog => "+",
        }
    }

    pub fn priority_boost(&self) -> i32 {
        match self {
            Self::Action => 14,
            Self::Navigation => 10,
            Self::Feed => 8,
            Self::Category => 6,
            Self::Article => 3,
            Self::Catalog => 0,
        }
    }
}

#[derive(Debug, Clone)]
pub enum PaletteAction {
    RefreshAllFeeds,
    RefreshDailyBrief,
    SyncFreeDirectory,
    ToggleBreakingWire,
    ToggleDigestHistory,
    ToggleUnreadOnly,
    ToggleSortOrder,
    MarkAllRead,
    OpenAddFeed,
    OpenMorningTriage,
    OpenSettings,
    OpenShortcuts,
    ExportOpml,
    SwitchAgent { id: String, name: String },
    SetViewMode(PresentationMode),
    Navigate(NavTarget),
    NavigateBack,
    NavigateForward,
    OpenArticle(i64),
    SubscribeCatalog(CatalogEntry),
    AiSummarizeCurrent,
    AiKeyTakeawaysCurrent,
    AiDeepAnalysisCurrent,
    FetchFullCurrent,
    QuickPeekCurrent,
    SendCurrentToResearch,
    ToggleFocusMode,
    FindConnections,
    RefreshStorylines,
    OpenCurrentInBrowser,
    QuitApp,
}

#[derive(Debug, Clone)]
pub struct PaletteItem {
    pub id: String,
    pub kind: PaletteKind,
    pub title: String,
    pub subtitle: String,
    pub keywords: String,
    pub shortcut: Option<&'static str>,
    pub badge: Option<String>,
    pub action: PaletteAction,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FuzzyMatch {
    pub score: i32,
    pub indices: Vec<usize>,
}

#[derive(Debug, Clone)]
pub struct PaletteMatch {
    pub item: PaletteItem,
    pub score: i32,
    pub title_match_indices: Vec<usize>,
}

pub struct PaletteContext<'a> {
    pub feeds: &'a [Feed],
    pub articles: &'a [Article],
    pub catalog: &'a [CatalogEntry],
    pub agents: &'a [AgentInfo],
    pub subscribed_urls: &'a HashSet<String>,
    pub preferred_agent: &'a str,
    pub show_breaking_wire: bool,
    pub show_digest_history: bool,
    pub unread_only: bool,
    pub sort_order: SortOrder,
    pub view_mode: PresentationMode,
    pub has_selected_article: bool,
    pub counts: &'a SmartCounts,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PrefixFilter {
    Actions,
    FeedsAndCategories,
    Catalog,
}

fn is_word_separator(ch: char) -> bool {
    matches!(
        ch,
        ' ' | '-' | '_' | '/' | ':' | '.' | '(' | ')' | '[' | ']' | '|' | '&'
    )
}

/// Case-insensitive Unicode subsequence fuzzy matcher with Zed/fzf-style scoring.
/// Returns `None` if `query` is not a subsequence of `target`.
pub fn fuzzy_match(query: &str, target: &str) -> Option<FuzzyMatch> {
    let q_chars: Vec<char> = query.trim().chars().flat_map(char::to_lowercase).collect();
    if q_chars.is_empty() {
        return Some(FuzzyMatch {
            score: 0,
            indices: Vec::new(),
        });
    }

    let orig_chars: Vec<char> = target.chars().collect();
    if orig_chars.is_empty() {
        return None;
    }
    let t_lower: Vec<char> = orig_chars
        .iter()
        .map(|c| c.to_lowercase().next().unwrap_or(*c))
        .collect();

    if q_chars.len() > t_lower.len() {
        return None;
    }

    // Fast rejection: confirm `q_chars` is a subsequence of `t_lower`.
    let mut qi = 0usize;
    for &tc in &t_lower {
        if tc == q_chars[qi] {
            qi += 1;
            if qi == q_chars.len() {
                break;
            }
        }
    }
    if qi < q_chars.len() {
        return None;
    }

    // Collect candidate start positions for q_chars[0] (capped for pathological inputs).
    let mut starts = Vec::new();
    for (idx, &tc) in t_lower.iter().enumerate() {
        if tc == q_chars[0] {
            starts.push(idx);
            if starts.len() >= 16 {
                break;
            }
        }
    }

    let mut best: Option<FuzzyMatch> = None;

    for start in starts {
        let mut indices = Vec::with_capacity(q_chars.len());
        let mut score: i32 = 0;
        let mut ti = start;
        let mut prev_match: Option<usize> = None;
        let mut consecutive_streak: i32 = 0;
        let mut matched_all = true;

        for &qc in &q_chars {
            let mut found = None;
            while ti < t_lower.len() {
                if t_lower[ti] == qc {
                    found = Some(ti);
                    ti += 1;
                    break;
                }
                ti += 1;
            }
            let Some(pos) = found else {
                matched_all = false;
                break;
            };

            score += 10;
            if pos == 0 {
                score += 24;
            } else {
                let prev_orig = orig_chars[pos - 1];
                let curr_orig = orig_chars[pos];
                if is_word_separator(prev_orig)
                    || (prev_orig.is_lowercase() && curr_orig.is_uppercase())
                {
                    score += 20;
                }
            }

            if let Some(pm) = prev_match {
                let gap = pos.saturating_sub(pm + 1);
                if gap == 0 {
                    consecutive_streak = (consecutive_streak + 1).min(4);
                    score += 16 + consecutive_streak * 3;
                } else {
                    consecutive_streak = 0;
                    score -= (gap.min(10) as i32) * 2;
                }
            }

            indices.push(pos);
            prev_match = Some(pos);
        }

        if !matched_all {
            continue;
        }

        // Exact & prefix match bonuses.
        if indices.len() == t_lower.len() && indices[0] == 0 {
            score += 120;
        } else if indices[0] == 0 && indices.last().copied() == Some(indices.len() - 1) {
            score += 60;
        }

        // Slight preference for shorter targets on ties.
        score -= (t_lower.len() as i32) / 4;

        let is_better = match &best {
            None => true,
            Some(prev) => score > prev.score,
        };
        if is_better {
            best = Some(FuzzyMatch { score, indices });
        }
    }

    best
}

pub fn step_selection(current: usize, len: usize, delta: isize) -> usize {
    if len == 0 {
        return 0;
    }
    let len_isize = len as isize;
    let next = (current as isize + delta).rem_euclid(len_isize);
    next as usize
}

pub fn build_palette_items(ctx: &PaletteContext<'_>) -> Vec<PaletteItem> {
    let mut items = Vec::new();

    // 1. Core App Actions
    items.push(PaletteItem {
        id: "act-refresh-all".into(),
        kind: PaletteKind::Action,
        title: "Refresh All Feeds".into(),
        subtitle: format!("Sync {} subscribed feeds now", ctx.feeds.len()),
        keywords: "sync fetch reload update rss".into(),
        shortcut: Some("R"),
        badge: None,
        action: PaletteAction::RefreshAllFeeds,
    });
    items.push(PaletteItem {
        id: "act-refresh-brief".into(),
        kind: PaletteKind::Action,
        title: "Refresh Daily Brief".into(),
        subtitle: "Generate a fresh deduplicated AI Daily Briefing edition".into(),
        keywords: "ai briefing digest summary news edition".into(),
        shortcut: None,
        badge: Some("AI".into()),
        action: PaletteAction::RefreshDailyBrief,
    });
    items.push(PaletteItem {
        id: "act-sync-directory".into(),
        kind: PaletteKind::Action,
        title: "Sync Free Directory".into(),
        subtitle: "Fetch 1,000+ community OPML feeds into local catalog cache".into(),
        keywords: "discover catalog opml community directory free".into(),
        shortcut: None,
        badge: None,
        action: PaletteAction::SyncFreeDirectory,
    });
    items.push(PaletteItem {
        id: "act-toggle-breaking-wire".into(),
        kind: PaletteKind::Action,
        title: "Toggle Breaking Wire".into(),
        subtitle: "Show or hide the live breaking wire sidebar in Daily Briefing".into(),
        keywords: "wire breaking news ticker sidebar briefing".into(),
        shortcut: None,
        badge: Some(if ctx.show_breaking_wire { "On" } else { "Off" }.into()),
        action: PaletteAction::ToggleBreakingWire,
    });
    items.push(PaletteItem {
        id: "act-toggle-digest-history".into(),
        kind: PaletteKind::Action,
        title: "Toggle Briefing History".into(),
        subtitle: "Show or hide previous Daily Briefing editions".into(),
        keywords: "digest archive past editions briefing".into(),
        shortcut: None,
        badge: Some(if ctx.show_digest_history { "On" } else { "Off" }.into()),
        action: PaletteAction::ToggleDigestHistory,
    });
    items.push(PaletteItem {
        id: "act-add-feed".into(),
        kind: PaletteKind::Action,
        title: "Subscribe to Feed".into(),
        subtitle: "Add a new RSS, Atom, JSON Feed, or website URL".into(),
        keywords: "add new rss atom url subscribe".into(),
        shortcut: Some("A"),
        badge: None,
        action: PaletteAction::OpenAddFeed,
    });
    items.push(PaletteItem {
        id: "act-mark-all-read".into(),
        kind: PaletteKind::Action,
        title: "Mark All Read in Current View".into(),
        subtitle: "Mark every article in the active feed or folder as read".into(),
        keywords: "read clear unread inbox".into(),
        shortcut: Some("Shift+A"),
        badge: None,
        action: PaletteAction::MarkAllRead,
    });
    items.push(PaletteItem {
        id: "act-toggle-unread-only".into(),
        kind: PaletteKind::Action,
        title: "Toggle Unread Only Filter".into(),
        subtitle: "Filter the article list to unread items only".into(),
        keywords: "filter unread hide read".into(),
        shortcut: None,
        badge: Some(if ctx.unread_only { "On" } else { "Off" }.into()),
        action: PaletteAction::ToggleUnreadOnly,
    });
    items.push(PaletteItem {
        id: "act-toggle-sort".into(),
        kind: PaletteKind::Action,
        title: "Toggle Article Sort Order".into(),
        subtitle: format!("Currently: {}", ctx.sort_order.label()),
        keywords: "sort newest oldest chronological order".into(),
        shortcut: None,
        badge: Some(ctx.sort_order.label().into()),
        action: PaletteAction::ToggleSortOrder,
    });
    items.push(PaletteItem {
        id: "act-export-opml".into(),
        kind: PaletteKind::Action,
        title: "Export OPML".into(),
        subtitle: "Save all subscriptions to ~/Downloads/omafeeds-subscriptions.opml".into(),
        keywords: "backup export opml subscriptions xml".into(),
        shortcut: None,
        badge: None,
        action: PaletteAction::ExportOpml,
    });
    items.push(PaletteItem {
        id: "act-morning-triage".into(),
        kind: PaletteKind::Action,
        title: "Open Morning Triage Deck".into(),
        subtitle: "Rapid keyboard-first catch-up stack for unread stories".into(),
        keywords: "triage catchup inbox zero deck unread".into(),
        shortcut: Some("T"),
        badge: None,
        action: PaletteAction::OpenMorningTriage,
    });
    items.push(PaletteItem {
        id: "act-open-settings".into(),
        kind: PaletteKind::Action,
        title: "Open Settings".into(),
        subtitle: "Configure Omarchy agents, reading preferences, OPML, and theme".into(),
        keywords: "preferences config options theme".into(),
        shortcut: Some(","),
        badge: None,
        action: PaletteAction::OpenSettings,
    });
    items.push(PaletteItem {
        id: "act-open-shortcuts".into(),
        kind: PaletteKind::Action,
        title: "Keyboard Shortcuts".into(),
        subtitle: "View all keyboard shortcuts".into(),
        keywords: "keys help hotkeys bindings".into(),
        shortcut: Some("?"),
        badge: None,
        action: PaletteAction::OpenShortcuts,
    });

    // View mode switching actions
    for (mode, shortcut) in [
        (PresentationMode::TitleOnly, "1"),
        (PresentationMode::Magazine, "2"),
        (PresentationMode::Cards, "3"),
        (PresentationMode::Post, "4"),
    ] {
        let active = ctx.view_mode == mode;
        items.push(PaletteItem {
            id: format!("act-view-{}", mode.short_label().to_lowercase()),
            kind: PaletteKind::Action,
            title: format!("View: {}", mode.label()),
            subtitle: "Switch reader presentation layout".into(),
            keywords: format!("layout presentation view {}", mode.short_label()),
            shortcut: Some(shortcut),
            badge: active.then(|| "Active".into()),
            action: PaletteAction::SetViewMode(mode),
        });
    }

    // Global reading & sense-making actions
    items.push(PaletteItem {
        id: "act-toggle-focus".into(),
        kind: PaletteKind::Action,
        title: "Toggle Focus Reading Mode".into(),
        subtitle: "Hide the sidebar and article list for distraction-free reading".into(),
        keywords: "focus zen reading fullscreen distraction free".into(),
        shortcut: Some("Z"),
        badge: None,
        action: PaletteAction::ToggleFocusMode,
    });
    items.push(PaletteItem {
        id: "act-find-connections".into(),
        kind: PaletteKind::Action,
        title: "Find Cross-Feed Connections & Tensions".into(),
        subtitle: "Synthesize hidden bridges and opposing angles across categories".into(),
        keywords: "bridges tensions connections sense making ai".into(),
        shortcut: None,
        badge: Some("AI".into()),
        action: PaletteAction::FindConnections,
    });
    items.push(PaletteItem {
        id: "act-refresh-storylines".into(),
        kind: PaletteKind::Action,
        title: "Update Living Storylines".into(),
        subtitle: "Refresh multi-day narrative arcs from recent feeds".into(),
        keywords: "storylines threads arcs update refresh ai".into(),
        shortcut: None,
        badge: Some("AI".into()),
        action: PaletteAction::RefreshStorylines,
    });

    // Current-article AI & browser actions
    if ctx.has_selected_article {
        items.push(PaletteItem {
            id: "act-quick-peek".into(),
            kind: PaletteKind::Action,
            title: "Quick Peek Current Article".into(),
            subtitle: "Open the slide-over preview drawer for the selected story".into(),
            keywords: "peek preview drawer glance".into(),
            shortcut: Some("Space"),
            badge: None,
            action: PaletteAction::QuickPeekCurrent,
        });
        items.push(PaletteItem {
            id: "act-fetch-full".into(),
            kind: PaletteKind::Action,
            title: "Fetch Full Article Content".into(),
            subtitle: "Extract the full readable web page for the selected story".into(),
            keywords: "readability full article extract text".into(),
            shortcut: Some("F"),
            badge: None,
            action: PaletteAction::FetchFullCurrent,
        });
        items.push(PaletteItem {
            id: "act-send-research".into(),
            kind: PaletteKind::Action,
            title: "Investigate / Research Current Article".into(),
            subtitle: "Open in the Investigation Desk for claim auditing and lateral reading".into(),
            keywords: "investigate research fact check claims lateral reading".into(),
            shortcut: None,
            badge: Some("AI".into()),
            action: PaletteAction::SendCurrentToResearch,
        });
        items.push(PaletteItem {
            id: "act-ai-summarize".into(),
            kind: PaletteKind::Action,
            title: "AI Summarize Current Article".into(),
            subtitle: "Generate a concise summary with your active Omarchy agent".into(),
            keywords: "ai summary tldr agent".into(),
            shortcut: Some("I"),
            badge: Some("AI".into()),
            action: PaletteAction::AiSummarizeCurrent,
        });
        items.push(PaletteItem {
            id: "act-ai-takeaways".into(),
            kind: PaletteKind::Action,
            title: "AI Key Takeaways (Current Article)".into(),
            subtitle: "Extract bullet-point takeaways with your active Omarchy agent".into(),
            keywords: "ai bullets takeaways highlights agent".into(),
            shortcut: None,
            badge: Some("AI".into()),
            action: PaletteAction::AiKeyTakeawaysCurrent,
        });
        items.push(PaletteItem {
            id: "act-ai-deep".into(),
            kind: PaletteKind::Action,
            title: "AI Deep Analysis (Current Article)".into(),
            subtitle: "Explain and critique the selected article".into(),
            keywords: "ai explain critique analysis agent".into(),
            shortcut: None,
            badge: Some("AI".into()),
            action: PaletteAction::AiDeepAnalysisCurrent,
        });
        items.push(PaletteItem {
            id: "act-open-browser".into(),
            kind: PaletteKind::Action,
            title: "Open Current Article in Browser".into(),
            subtitle: "Launch the original article URL externally".into(),
            keywords: "external link web browser open".into(),
            shortcut: Some("V"),
            badge: None,
            action: PaletteAction::OpenCurrentInBrowser,
        });
    }

    // Switch Agent actions
    let is_default_agent = ctx.preferred_agent.is_empty() || ctx.preferred_agent == "default";
    items.push(PaletteItem {
        id: "act-agent-default".into(),
        kind: PaletteKind::Action,
        title: "Switch Agent: Omarchy Default".into(),
        subtitle: "Follow `omarchy default agent`".into(),
        keywords: "ai agent switch model omarchy default".into(),
        shortcut: None,
        badge: is_default_agent.then(|| "Active".into()),
        action: PaletteAction::SwitchAgent {
            id: "default".into(),
            name: "Omarchy Default".into(),
        },
    });
    for agent in ctx.agents {
        let is_active = ctx.preferred_agent == agent.id;
        let status = if agent.is_omarchy_default && agent.available {
            "Omarchy default · Installed"
        } else if agent.available {
            "Installed"
        } else {
            "Not installed"
        };
        items.push(PaletteItem {
            id: format!("act-agent-{}", agent.id),
            kind: PaletteKind::Action,
            title: format!("Switch Agent: {}", agent.name),
            subtitle: format!("{status} · {}", agent.description),
            keywords: format!("ai agent switch {} {}", agent.id, agent.binary),
            shortcut: None,
            badge: if is_active {
                Some("Active".into())
            } else if !agent.available {
                Some("Unavailable".into())
            } else {
                None
            },
            action: PaletteAction::SwitchAgent {
                id: agent.id.clone(),
                name: agent.name.clone(),
            },
        });
    }

    items.push(PaletteItem {
        id: "act-quit".into(),
        kind: PaletteKind::Action,
        title: "Quit Omafeeds".into(),
        subtitle: "Exit the application".into(),
        keywords: "exit close quit".into(),
        shortcut: Some("Ctrl+Q"),
        badge: None,
        action: PaletteAction::QuitApp,
    });

    // 2. Smart Views / Navigation
    let smart_views = [
        (
            "nav-briefing",
            "Go to AI Daily Briefing",
            "Deduplicated daily edition & breaking wire",
            "briefing digest ai news",
            Some("G B"),
            None,
            NavTarget::AiBriefing,
        ),
        (
            "nav-all",
            "Go to All Articles",
            "Every article across subscribed feeds",
            "all articles stream reader",
            Some("G A"),
            (ctx.counts.all > 0).then(|| format!("{}", ctx.counts.all)),
            NavTarget::AllArticles,
        ),
        (
            "nav-unread",
            "Go to Unread",
            "Unread articles waiting for review",
            "unread inbox new",
            Some("G U"),
            (ctx.counts.unread > 0).then(|| format!("{}", ctx.counts.unread)),
            NavTarget::Unread,
        ),
        (
            "nav-starred",
            "Go to Starred",
            "Starred favorite articles",
            "starred favorites bookmarks",
            Some("G S"),
            (ctx.counts.starred > 0).then(|| format!("{}", ctx.counts.starred)),
            NavTarget::Starred,
        ),
        (
            "nav-read-later",
            "Go to Read Later",
            "Saved reading queue",
            "read later saved queue",
            None,
            (ctx.counts.read_later > 0).then(|| format!("{}", ctx.counts.read_later)),
            NavTarget::ReadLater,
        ),
        (
            "nav-discover",
            "Go to Discover & Catalog",
            "Browse curated feeds, free OPML directories, and AI feed search",
            "discover catalog browse explore",
            Some("G D"),
            (!ctx.catalog.is_empty()).then(|| format!("{}", ctx.catalog.len())),
            NavTarget::Discover,
        ),
        (
            "nav-storylines",
            "Go to Living Storylines",
            "Track multi-day narrative arcs across news, tech, and essays",
            "storylines threads arcs timeline evolving",
            Some("G L"),
            None,
            NavTarget::Storylines,
        ),
        (
            "nav-research",
            "Go to Research & Investigation Desk",
            "Audit claims, check writer/publisher provenance, and map topics",
            "research investigation dossier project graph facts subjects",
            Some("G R"),
            None,
            NavTarget::Research,
        ),
    ];
    for (id, title, subtitle, keywords, shortcut, badge, target) in smart_views {
        items.push(PaletteItem {
            id: id.into(),
            kind: PaletteKind::Navigation,
            title: title.into(),
            subtitle: subtitle.into(),
            keywords: keywords.into(),
            shortcut,
            badge,
            action: PaletteAction::Navigate(target),
        });
    }

    items.push(PaletteItem {
        id: "nav-history-back".into(),
        kind: PaletteKind::Navigation,
        title: "Navigate Back".into(),
        subtitle: "Return to previous view, feed, or article".into(),
        keywords: "back previous history mouse".into(),
        shortcut: Some("Alt+←"),
        badge: None,
        action: PaletteAction::NavigateBack,
    });
    items.push(PaletteItem {
        id: "nav-history-forward".into(),
        kind: PaletteKind::Navigation,
        title: "Navigate Forward".into(),
        subtitle: "Step forward in navigation history".into(),
        keywords: "forward next history mouse".into(),
        shortcut: Some("Alt+→"),
        badge: None,
        action: PaletteAction::NavigateForward,
    });

    // 3. Categories (grouped from subscribed feeds)
    let mut cat_stats: BTreeMap<&str, (usize, usize)> = BTreeMap::new();
    for feed in ctx.feeds {
        let entry = cat_stats.entry(feed.category.as_str()).or_insert((0, 0));
        entry.0 += 1;
        entry.1 += feed.unread_count;
    }
    for (cat, (feed_count, unread)) in cat_stats {
        items.push(PaletteItem {
            id: format!("cat-{cat}"),
            kind: PaletteKind::Category,
            title: cat.to_string(),
            subtitle: format!(
                "{feed_count} feed{}",
                if feed_count == 1 { "" } else { "s" }
            ),
            keywords: format!("category folder {cat}"),
            shortcut: None,
            badge: (unread > 0).then(|| format!("{unread} unread")),
            action: PaletteAction::Navigate(NavTarget::Category(cat.to_string())),
        });
    }

    // 4. Subscribed Feeds
    for feed in ctx.feeds {
        items.push(PaletteItem {
            id: format!("feed-{}", feed.id),
            kind: PaletteKind::Feed,
            title: feed.title.clone(),
            subtitle: format!("{} · {}", feed.category, feed.site_url),
            keywords: format!("{} {} {}", feed.category, feed.url, feed.description),
            shortcut: None,
            badge: (feed.unread_count > 0).then(|| format!("{} unread", feed.unread_count)),
            action: PaletteAction::Navigate(NavTarget::Feed(feed.id)),
        });
    }

    // 5. Recent Articles
    let mut seen_articles = HashSet::new();
    for article in ctx.articles {
        if !seen_articles.insert(article.id) {
            continue;
        }
        items.push(PaletteItem {
            id: format!("article-{}", article.id),
            kind: PaletteKind::Article,
            title: truncate_clean(&article.title, 88),
            subtitle: format!(
                "{} · {} · {}",
                article.feed_title,
                article.feed_category,
                article.relative_time()
            ),
            keywords: format!(
                "{} {} {}",
                article.feed_title,
                article.author.as_deref().unwrap_or(""),
                article.url
            ),
            shortcut: None,
            badge: if article.is_starred {
                Some("★".into())
            } else if !article.is_read {
                Some("Unread".into())
            } else {
                None
            },
            action: PaletteAction::OpenArticle(article.id),
        });
    }

    // 6. Catalog Feeds (O(1) feed lookup by normalized URL)
    let feed_id_by_url: std::collections::HashMap<String, i64> = ctx
        .feeds
        .iter()
        .map(|f| (f.url.trim_end_matches('/').to_lowercase(), f.id))
        .collect();
    for entry in ctx.catalog {
        let norm_url = entry.url.trim_end_matches('/').to_lowercase();
        let existing_feed_id = if ctx.subscribed_urls.contains(&norm_url) {
            feed_id_by_url.get(&norm_url).copied()
        } else {
            None
        };

        let (badge, action) = if let Some(fid) = existing_feed_id {
            (
                Some("Subscribed".into()),
                PaletteAction::Navigate(NavTarget::Feed(fid)),
            )
        } else {
            (
                Some(if entry.verified {
                    "+ Subscribe".into()
                } else {
                    "+ Add".into()
                }),
                PaletteAction::SubscribeCatalog(entry.clone()),
            )
        };

        items.push(PaletteItem {
            id: format!("catalog-{}", entry.id),
            kind: PaletteKind::Catalog,
            title: entry.title.clone(),
            subtitle: format!(
                "{} · {}",
                entry.category,
                truncate_clean(&entry.description, 64)
            ),
            keywords: format!(
                "{} {} {} {}",
                entry.category,
                entry.tags.join(" "),
                entry.url,
                entry.site_url
            ),
            shortcut: None,
            badge,
            action,
        });
    }

    items
}

pub fn filter_palette_items(
    items: &[PaletteItem],
    raw_query: &str,
    limit: usize,
) -> Vec<PaletteMatch> {
    let trimmed = raw_query.trim();
    let (prefix_filter, query) = if let Some(rest) = trimmed.strip_prefix('>') {
        (Some(PrefixFilter::Actions), rest.trim())
    } else if let Some(rest) = trimmed.strip_prefix('@') {
        (Some(PrefixFilter::FeedsAndCategories), rest.trim())
    } else if let Some(rest) = trimmed.strip_prefix('+') {
        (Some(PrefixFilter::Catalog), rest.trim())
    } else {
        (None, trimmed)
    };

    let matches_filter = |kind: PaletteKind| -> bool {
        match prefix_filter {
            None => true,
            Some(PrefixFilter::Actions) => kind == PaletteKind::Action,
            Some(PrefixFilter::FeedsAndCategories) => {
                matches!(kind, PaletteKind::Feed | PaletteKind::Category)
            }
            Some(PrefixFilter::Catalog) => kind == PaletteKind::Catalog,
        }
    };

    if query.is_empty() {
        return items
            .iter()
            .filter(|item| matches_filter(item.kind))
            .take(limit)
            .cloned()
            .map(|item| PaletteMatch {
                item,
                score: 0,
                title_match_indices: Vec::new(),
            })
            .collect();
    }

    let tokens: Vec<&str> = query.split_whitespace().collect();
    let mut scored: Vec<PaletteMatch> = Vec::new();

    for item in items {
        if !matches_filter(item.kind) {
            continue;
        }

        let title_m = fuzzy_match(query, &item.title);
        let subtitle_m = fuzzy_match(query, &item.subtitle);
        let keywords_m = fuzzy_match(query, &item.keywords);

        let mut best_score: Option<i32> = None;
        let mut title_indices = Vec::new();

        if let Some(m) = title_m {
            best_score = Some(m.score);
            title_indices = m.indices;
        }
        if let Some(m) = subtitle_m {
            let s = (m.score * 65) / 100;
            if best_score.is_none_or(|b| s > b) {
                best_score = Some(s);
                title_indices.clear();
            }
        }
        if let Some(m) = keywords_m {
            let s = (m.score * 55) / 100;
            if best_score.is_none_or(|b| s > b) {
                best_score = Some(s);
                title_indices.clear();
            }
        }

        // Multi-token fallback (e.g. "switch grok" or "tech rust") across combined fields.
        if best_score.is_none() && tokens.len() > 1 {
            let combined = format!("{} {} {}", item.title, item.subtitle, item.keywords);
            let mut total = 0i32;
            let mut all_ok = true;
            for tok in &tokens {
                if let Some(m) = fuzzy_match(tok, &combined) {
                    total += (m.score * 75) / 100;
                } else {
                    all_ok = false;
                    break;
                }
            }
            if all_ok {
                best_score = Some(total);
            }
        }

        if let Some(score) = best_score {
            scored.push(PaletteMatch {
                score: score + item.kind.priority_boost(),
                title_match_indices: title_indices,
                item: item.clone(),
            });
        }
    }

    scored.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then_with(|| a.item.title.cmp(&b.item.title))
    });
    scored.truncate(limit);
    scored
}

// --- GPUI Integration & Modal Rendering ---

impl OmafeedsApp {
    pub fn open_command_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.agents = discover_agents();

        let (recent_articles, full_catalog) = if let Ok(db) = self.storage.lock() {
            let recent = db
                .query_articles_filtered(
                    &NavTarget::AllArticles,
                    false,
                    "",
                    &self.settings.mute_keywords,
                    SortOrder::NewestFirst,
                    100,
                )
                .unwrap_or_default();
            let catalog = db.list_catalog(None, "").unwrap_or_default();
            (recent, catalog)
        } else {
            (self.articles.clone(), self.catalog_entries.clone())
        };

        let mut merged_articles = self.articles.clone();
        merged_articles.extend(recent_articles);

        let pctx = PaletteContext {
            feeds: &self.feeds,
            articles: &merged_articles,
            catalog: &full_catalog,
            agents: &self.agents,
            subscribed_urls: &self.subscribed_urls,
            preferred_agent: &self.settings.preferred_agent,
            show_breaking_wire: self.show_breaking_wire,
            show_digest_history: self.show_digest_history,
            unread_only: self.unread_only,
            sort_order: self.sort_order,
            view_mode: self.view_mode,
            has_selected_article: self.selected_article_id.is_some(),
            counts: &self.counts,
        };

        self.palette_items = build_palette_items(&pctx);
        self.palette_results = filter_palette_items(&self.palette_items, "", PALETTE_MAX_RESULTS);
        self.palette_selected = 0;
        self.active_modal = Some(ActiveModal::CommandPalette);
        self.palette_input.update(cx, |inp, cx| inp.clear(window, cx));
        let h = self.palette_input.read(cx).focus_handle(cx);
        h.focus(window, cx);
        self.palette_scroll.scroll_to_item(0);
        cx.notify();
    }

    pub fn close_command_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.active_modal == Some(ActiveModal::CommandPalette) {
            self.active_modal = None;
            self.focus_handle.focus(window, cx);
            cx.notify();
        }
    }

    pub fn on_toggle_command_palette(
        &mut self,
        _: &ToggleCommandPalette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.active_modal == Some(ActiveModal::CommandPalette) {
            self.close_command_palette(window, cx);
        } else {
            self.open_command_palette(window, cx);
        }
    }

    pub fn update_palette_filter(&mut self, query: &str, cx: &mut Context<Self>) {
        self.palette_results =
            filter_palette_items(&self.palette_items, query, PALETTE_MAX_RESULTS);
        self.palette_selected = 0;
        self.palette_scroll.scroll_to_item(0);
        cx.notify();
    }

    pub fn palette_move_selection(&mut self, delta: isize, cx: &mut Context<Self>) {
        if self.palette_results.is_empty() {
            return;
        }
        self.palette_selected =
            step_selection(self.palette_selected, self.palette_results.len(), delta);
        self.palette_scroll.scroll_to_item(self.palette_selected);
        cx.notify();
    }

    pub fn palette_confirm_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(action) = self
            .palette_results
            .get(self.palette_selected)
            .map(|m| m.item.action.clone())
        else {
            return;
        };
        self.execute_palette_action(action, window, cx);
    }

    pub fn execute_palette_action(
        &mut self,
        action: PaletteAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Close palette first; actions that open another modal will re-set active_modal.
        self.active_modal = None;
        self.focus_handle.focus(window, cx);

        match action {
            PaletteAction::RefreshAllFeeds => {
                self.refresh_all_feeds(cx);
            }
            PaletteAction::RefreshDailyBrief => {
                self.select_nav(NavTarget::AiBriefing, cx);
                self.generate_daily_briefing(cx);
            }
            PaletteAction::SyncFreeDirectory => {
                self.select_nav(NavTarget::Discover, cx);
                self.sync_community_directories(cx);
            }
            PaletteAction::ToggleBreakingWire => {
                self.show_breaking_wire = !self.show_breaking_wire;
                self.status_message = Some(if self.show_breaking_wire {
                    "Breaking Wire enabled".into()
                } else {
                    "Breaking Wire hidden".into()
                });
                cx.notify();
            }
            PaletteAction::ToggleDigestHistory => {
                self.show_digest_history = !self.show_digest_history;
                cx.notify();
            }
            PaletteAction::ToggleUnreadOnly => {
                self.unread_only = !self.unread_only;
                self.reload_articles(cx);
            }
            PaletteAction::ToggleSortOrder => {
                self.sort_order = self.sort_order.toggle();
                self.settings.sort_order = self.sort_order;
                let _ = self.settings.save();
                self.reload_articles(cx);
            }
            PaletteAction::MarkAllRead => {
                self.mark_all_current_read(cx);
            }
            PaletteAction::OpenAddFeed => {
                self.open_add_feed_modal(window, cx);
            }
            PaletteAction::OpenMorningTriage => {
                self.open_triage_deck(cx);
            }
            PaletteAction::OpenSettings => {
                self.open_settings_modal(None, cx);
            }
            PaletteAction::OpenShortcuts => {
                self.active_modal = Some(ActiveModal::Shortcuts);
                cx.notify();
            }
            PaletteAction::ExportOpml => {
                self.export_opml_to_downloads(cx);
            }
            PaletteAction::SwitchAgent { id, name } => {
                if id != "default"
                    && id != "custom"
                    && self
                        .agents
                        .iter()
                        .find(|a| a.id == id)
                        .is_some_and(|a| !a.available)
                {
                    self.error_message = Some(format!(
                        "{name} is not installed on PATH — pick an installed agent instead"
                    ));
                    cx.notify();
                    return;
                }
                self.settings.preferred_agent = id;
                let _ = self.settings.save();
                self.status_message = Some(format!("Switched Omarchy agent to {name}"));
                cx.notify();
            }
            PaletteAction::SetViewMode(mode) => {
                self.set_view_mode(mode, cx);
            }
            PaletteAction::Navigate(target) => {
                self.select_nav(target, cx);
            }
            PaletteAction::NavigateBack => {
                self.navigate_back(cx);
            }
            PaletteAction::NavigateForward => {
                self.navigate_forward(cx);
            }
            PaletteAction::OpenArticle(article_id) => {
                self.open_article_in_reader(article_id, cx);
            }
            PaletteAction::SubscribeCatalog(entry) => {
                self.subscribe_catalog_entry(entry, cx);
            }
            PaletteAction::AiSummarizeCurrent => {
                self.run_ai_on_selected(AiActionKind::Summarize, cx);
            }
            PaletteAction::AiKeyTakeawaysCurrent => {
                self.run_ai_on_selected(AiActionKind::KeyTakeaways, cx);
            }
            PaletteAction::AiDeepAnalysisCurrent => {
                self.run_ai_on_selected(AiActionKind::ExplainAndCritique, cx);
            }
            PaletteAction::FetchFullCurrent => {
                if let Some(id) = self.selected_article_id {
                    self.fetch_full_article_for(id, false, cx);
                }
            }
            PaletteAction::QuickPeekCurrent => {
                if let Some(id) = self.selected_article_id {
                    self.open_quick_peek(id, cx);
                }
            }
            PaletteAction::SendCurrentToResearch => {
                if let Some(id) = self.selected_article_id {
                    self.send_article_to_research(id, cx);
                }
            }
            PaletteAction::ToggleFocusMode => {
                self.toggle_focus_mode(cx);
            }
            PaletteAction::FindConnections => {
                self.select_nav(NavTarget::AiBriefing, cx);
                let win = self.brief_window;
                self.find_connections(win, false, cx);
            }
            PaletteAction::RefreshStorylines => {
                self.select_nav(NavTarget::Storylines, cx);
                self.refresh_storylines(cx);
            }
            PaletteAction::OpenCurrentInBrowser => {
                if let Some(url) = self.selected_article().map(|a| a.url.clone()) {
                    self.open_article_in_browser(&url, cx);
                }
            }
            PaletteAction::QuitApp => {
                self.stop_video_silent(cx);
                cx.quit();
            }
        }
    }

    pub fn render_command_palette_modal(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = self.theme.clone();
        let result_count = self.palette_results.len();

        let mut list = div()
            .id("palette-results-scroll")
            .flex_1()
            .max_h(px(380.0))
            .overflow_y_scroll()
            .track_scroll(&self.palette_scroll)
            .flex()
            .flex_col()
            .py_1();

        if self.palette_results.is_empty() {
            list = list.child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .py_8()
                    .px_4()
                    .gap_1()
                    .child(
                        div()
                            .text_sm()
                            .text_color(t.fg_muted)
                            .child("No matching commands, feeds, articles, or catalog entries"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(t.fg_subtle)
                            .child("Try `>` for actions, `@` for feeds, or `+` for catalog feeds"),
                    ),
            );
        } else {
            for (idx, matched) in self.palette_results.iter().enumerate() {
                let selected = idx == self.palette_selected;
                let item = &matched.item;
                let action_clone = item.action.clone();
                let t_r = t.clone();

                let kind_color = match item.kind {
                    PaletteKind::Action => t_r.accent,
                    PaletteKind::Navigation => t_r.yellow,
                    PaletteKind::Feed => t_r.blue,
                    PaletteKind::Category => t_r.magenta,
                    PaletteKind::Article => t_r.green,
                    PaletteKind::Catalog => t_r.cyan,
                };

                list = list.child(
                    div()
                        .id(SharedString::from(format!("palette-row-{idx}-{}", item.id)))
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .px_3()
                        .py_2()
                        .border_l_2()
                        .border_color(if selected {
                            t_r.accent
                        } else {
                            gpui::transparent_black()
                        })
                        .bg(if selected {
                            t_r.accent_soft
                        } else {
                            gpui::transparent_black()
                        })
                        .hover(|s| {
                            if selected {
                                s
                            } else {
                                s.bg(t_r.surface_hover)
                            }
                        })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.execute_palette_action(action_clone.clone(), window, cx);
                        }))
                        // Left: icon + title/subtitle
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2p5()
                                .flex_1()
                                .min_w(px(0.0))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .w(px(22.0))
                                        .h(px(22.0))
                                        .flex_shrink_0()
                                        .rounded(t_r.small_radius())
                                        .bg(kind_color.opacity(0.15))
                                        .text_xs()
                                        .font_weight(gpui::FontWeight::BOLD)
                                        .text_color(kind_color)
                                        .child(item.kind.icon()),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .flex_1()
                                        .min_w(px(0.0))
                                        .child(render_highlighted_title(
                                            &item.title,
                                            &matched.title_match_indices,
                                            if selected { t_r.fg_bright } else { t_r.fg },
                                            t_r.accent,
                                            selected,
                                        ))
                                        .when(!item.subtitle.is_empty(), |el| {
                                            el.child(
                                                div()
                                                    .text_xs()
                                                    .text_color(t_r.fg_muted)
                                                    .truncate()
                                                    .child(item.subtitle.clone()),
                                            )
                                        }),
                                ),
                        )
                        // Right: kind pill, optional badge, optional shortcut keycap
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1p5()
                                .flex_shrink_0()
                                .when_some(item.badge.clone(), |el, badge| {
                                    let is_active_badge = badge == "Active" || badge == "On";
                                    el.child(
                                        div()
                                            .px_1p5()
                                            .py_0p5()
                                            .rounded(t_r.small_radius())
                                            .bg(if is_active_badge {
                                                t_r.accent
                                            } else {
                                                t_r.bg_elevated
                                            })
                                            .text_xs()
                                            .text_color(if is_active_badge {
                                                t_r.accent_fg
                                            } else {
                                                t_r.fg_muted
                                            })
                                            .child(badge),
                                    )
                                })
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(t_r.fg_subtle)
                                        .child(item.kind.label()),
                                )
                                .when_some(item.shortcut, |el, key| {
                                    el.child(
                                        div()
                                            .px_1p5()
                                            .py_0p5()
                                            .rounded(t_r.small_radius())
                                            .bg(t_r.bg_elevated)
                                            .border_1()
                                            .border_color(t_r.border_subtle)
                                            .font_family(t_r.mono_font.clone())
                                            .text_xs()
                                            .text_color(t_r.accent)
                                            .child(key),
                                    )
                                }),
                        ),
                );
            }
        }

        div()
            .id("command-palette-dialog")
            .key_context("CommandPalette")
            .on_action(cx.listener(|this, _: &PaletteUp, _, cx| {
                this.palette_move_selection(-1, cx);
            }))
            .on_action(cx.listener(|this, _: &PaletteDown, _, cx| {
                this.palette_move_selection(1, cx);
            }))
            .on_action(cx.listener(|this, _: &PaletteConfirm, window, cx| {
                this.palette_confirm_selected(window, cx);
            }))
            .on_action(cx.listener(|this, _: &PaletteClose, window, cx| {
                this.close_command_palette(window, cx);
            }))
            .on_click(cx.listener(|this, _, window, cx| {
                cx.stop_propagation();
                let h = this.palette_input.read(cx).focus_handle(cx);
                h.focus(window, cx);
            }))
            .w(px(640.0))
            .max_h(px(520.0))
            .rounded(t.radius())
            .bg(t.modal_bg())
            .border_1()
            .border_color(t.glass_border())
            .shadow_lg()
            .overflow_hidden()
            .flex()
            .flex_col()
            // Top search bar
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2p5()
                    .px_3p5()
                    .py_3()
                    .rounded_t(t.inner_radius())
                    .bg(t.bg_dark)
                    .border_b_1()
                    .border_color(t.border_subtle)
                    .child(
                        div()
                            .font_family(t.mono_font.clone())
                            .text_base()
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(t.accent)
                            .child("❯"),
                    )
                    .child(div().flex_1().child(self.palette_input.clone()))
                    .child(
                        div()
                            .text_xs()
                            .text_color(t.fg_subtle)
                            .child(format!("{result_count}")),
                    )
                    .child(
                        div()
                            .px_1p5()
                            .py_0p5()
                            .rounded(t.small_radius())
                            .bg(t.bg_elevated)
                            .border_1()
                            .border_color(t.border_subtle)
                            .font_family(t.mono_font.clone())
                            .text_xs()
                            .text_color(t.fg_muted)
                            .child("ESC"),
                    ),
            )
            // Scrollable fuzzy results
            .child(list)
            // Launcher footer bar
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px_3p5()
                    .py_1p5()
                    .rounded_b(t.inner_radius())
                    .bg(t.bg_darker)
                    .border_t_1()
                    .border_color(t.border_subtle)
                    .text_xs()
                    .text_color(t.fg_subtle)
                    .child("↑↓ navigate · ↵ run · esc close")
                    .child("> actions · @ feeds · + catalog"),
            )
    }
}

fn render_highlighted_title(
    title: &str,
    match_indices: &[usize],
    base_color: gpui::Hsla,
    accent_color: gpui::Hsla,
    selected: bool,
) -> impl IntoElement {
    let base_weight = if selected {
        gpui::FontWeight::SEMIBOLD
    } else {
        gpui::FontWeight::MEDIUM
    };
    if match_indices.is_empty() {
        return div()
            .text_sm()
            .font_weight(base_weight)
            .text_color(base_color)
            .truncate()
            .child(title.to_string())
            .into_any_element();
    }

    let match_set: HashSet<usize> = match_indices.iter().copied().collect();
    let mut row = div()
        .flex()
        .items_center()
        .min_w(px(0.0))
        .overflow_hidden()
        .text_sm();

    let mut cur_buf = String::new();
    let mut cur_hit = false;
    for (idx, ch) in title.chars().enumerate() {
        let is_hit = match_set.contains(&idx);
        if idx > 0 && is_hit != cur_hit {
            let chunk = std::mem::take(&mut cur_buf);
            row = row.child(
                div()
                    .whitespace_nowrap()
                    .font_weight(if cur_hit {
                        gpui::FontWeight::BOLD
                    } else {
                        base_weight
                    })
                    .text_color(if cur_hit { accent_color } else { base_color })
                    .child(chunk),
            );
        }
        cur_hit = is_hit;
        cur_buf.push(ch);
    }
    if !cur_buf.is_empty() {
        row = row.child(
            div()
                .whitespace_nowrap()
                .font_weight(if cur_hit {
                    gpui::FontWeight::BOLD
                } else {
                    base_weight
                })
                .text_color(if cur_hit { accent_color } else { base_color })
                .child(cur_buf),
        );
    }
    row.into_any_element()
}
