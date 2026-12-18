use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use gpui::{
    App, ClipboardItem, Context, Entity, FocusHandle, Focusable, KeyBinding, MouseButton,
    NavigationDirection, ScrollHandle, Window, actions, div, point, prelude::*, px,
};

use crate::agent::{
    discover_agents, populate_category_with_agent, resolve_active_agent, run_article_ai_action,
    run_coverage_comparison, run_scoped_daily_digest, search_feeds_with_agent,
    verify_catalog_entries_parallel,
};
use crate::bridges::{
    BRIDGE_QUERY_LIMIT, CrossFeedSense, bridges_cache_key, run_cross_feed_synthesis,
    select_bridge_candidates,
};
use crate::catalog::{all_catalog_categories, fetch_community_directories};
use crate::config::{PipCorner, UserSettings, VideoPipMode};
use crate::feeds::{
    discover_and_fetch_feed, discover_site_icons, discover_transparent_logos, fetch_and_parse_feed,
    parse_content_blocks, repair_feed_from_site, usable_site_icon_url,
};
use crate::graph::RelatedArticle;
use crate::service::{fetch_feeds_concurrent, persist_feed_fetches};
use crate::images::{
    HeaderLogo, cached_path_for, fetch_image_cached, peek_cached_cover_accent_hex,
    warm_cover_accent_hex,
};
use crate::ui::site_mark::warm_icon_ink;
use crate::investigation::{InvestigationDossier, LocalArchiveContext};
use crate::ipc::{IpcCommand, IpcServerGuard, spawn_ipc_server};
use crate::models::{
    AgentInfo, AiActionKind, Article, BriefScope, BriefStory, BriefWindow, CatalogEntry,
    ContentBlock, CoverageComparison, DailyBriefEdition, DigestRecord, Feed, FeedHealthReport,
    FeedHealthStatus, NavTarget, PresentationMode, SmartCounts, SortOrder, VideoProvider,
};
use crate::signals::{
    add_rule, dispatch_watchlist_notifications, matched_watchlist_topics, remove_rule,
};
use crate::readability::{fetch_full_article, is_likely_truncated_teaser};
use crate::research::{
    ProjectDraft, ProjectEdge, ResearchClip, ResearchProject, ResearchRecord, ResearchSubject,
};
use crate::storage::Storage;
use crate::storylines::{DEFAULT_STORYLINES_WINDOW_DAYS, Storyline};
use crate::theme::{OmarchyTheme, spawn_theme_watcher};
use crate::top_stories::{BarPluginStatus, refresh_bar_status_file, refresh_bar_status_file_with_settings};
use crate::ui::command_palette::{PaletteItem, PaletteMatch};
use crate::ui::context_menu::ContextMenuState;
use crate::ui::investigation::ResearchLens;
use crate::ui::nav_history::{NavEntry, NavHistory};
use crate::ui::text_input::{TextInput, TextInputEvent, bind_text_input_keys};
use crate::ui::triage::{TriageDecision, TriageSession};
use crate::video::{
    EmbeddedVideoCommand, EmbeddedVideoSession, EmbeddedVideoSnapshot, LaunchOutcome, PlaybackPoll,
    VideoPlayer, detect_video_backends, has_embedded_libmpv,
};

const ARTICLE_PAGE_SIZE: usize = 250;

actions!(
    omafeeds,
    [
        NextArticle,
        PrevArticle,
        ToggleRead,
        ToggleStar,
        ToggleReadLater,
        OpenExternal,
        FetchFullArticle,
        PlayVideo,
        RefreshAll,
        MarkAllRead,
        FocusSearch,
        OpenAddFeed,
        OpenSettings,
        ToggleShortcuts,
        ViewTitleList,
        ViewMagazine,
        ViewCards,
        ViewPost,
        GoAllArticles,
        GoUnread,
        GoStarred,
        GoDiscover,
        GoBriefing,
        GoStorylines,
        GoResearch,
        NavigateBack,
        NavigateForward,
        AiSummarizeCurrent,
        ToggleFocusMode,
        OpenTriage,
        QuickPeek,
        TriageArchive,
        TriageUndo,
        TriageOpenFull,
        CloseOverlay,
        QuitApp,
        ToggleCommandPalette,
        PaletteUp,
        PaletteDown,
        PaletteConfirm,
        PaletteClose,
    ]
);

pub fn bind_app_keys(cx: &mut App) {
    bind_text_input_keys(cx);
    let reader = Some("Reader && !TextInput && !CommandPalette");
    cx.bind_keys([
        KeyBinding::new("ctrl-q", QuitApp, None),
        KeyBinding::new("ctrl-k", ToggleCommandPalette, None),
        KeyBinding::new("up", PaletteUp, Some("CommandPalette")),
        KeyBinding::new("down", PaletteDown, Some("CommandPalette")),
        KeyBinding::new("ctrl-p", PaletteUp, Some("CommandPalette")),
        KeyBinding::new("ctrl-n", PaletteDown, Some("CommandPalette")),
        KeyBinding::new("enter", PaletteConfirm, Some("CommandPalette && !TextInput")),
        KeyBinding::new("escape", PaletteClose, Some("CommandPalette && !TextInput")),
        KeyBinding::new("escape", CloseOverlay, Some("!TextInput && !CommandPalette")),
        KeyBinding::new("j", NextArticle, reader),
        KeyBinding::new("down", NextArticle, reader),
        KeyBinding::new("n", NextArticle, reader),
        KeyBinding::new("k", PrevArticle, reader),
        KeyBinding::new("up", PrevArticle, reader),
        KeyBinding::new("p", PlayVideo, reader),
        KeyBinding::new("m", ToggleRead, reader),
        KeyBinding::new("s", ToggleStar, reader),
        KeyBinding::new("l", ToggleReadLater, reader),
        KeyBinding::new("v", OpenExternal, reader),
        KeyBinding::new("f", FetchFullArticle, reader),
        KeyBinding::new("r", RefreshAll, reader),
        KeyBinding::new("shift-a", MarkAllRead, reader),
        KeyBinding::new("/", FocusSearch, reader),
        KeyBinding::new("ctrl-f", FocusSearch, None),
        KeyBinding::new("a", OpenAddFeed, reader),
        KeyBinding::new(",", OpenSettings, reader),
        KeyBinding::new("?", ToggleShortcuts, reader),
        KeyBinding::new("shift-/", ToggleShortcuts, reader),
        KeyBinding::new("1", ViewTitleList, reader),
        KeyBinding::new("2", ViewMagazine, reader),
        KeyBinding::new("3", ViewCards, reader),
        KeyBinding::new("4", ViewPost, reader),
        KeyBinding::new("g a", GoAllArticles, reader),
        KeyBinding::new("g u", GoUnread, reader),
        KeyBinding::new("g s", GoStarred, reader),
        KeyBinding::new("g d", GoDiscover, reader),
        KeyBinding::new("g b", GoBriefing, reader),
        KeyBinding::new("g l", GoStorylines, reader),
        KeyBinding::new("g r", GoResearch, reader),
        KeyBinding::new("alt-left", NavigateBack, Some("Reader && !TextInput")),
        KeyBinding::new("alt-right", NavigateForward, Some("Reader && !TextInput")),
        KeyBinding::new("i", AiSummarizeCurrent, reader),
        KeyBinding::new("z", ToggleFocusMode, reader),
        KeyBinding::new("t", OpenTriage, reader),
        KeyBinding::new("space", QuickPeek, reader),
        KeyBinding::new("e", TriageArchive, reader),
        KeyBinding::new("u", TriageUndo, reader),
        KeyBinding::new("enter", TriageOpenFull, reader),
    ]);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActiveModal {
    AddFeed,
    Settings,
    Shortcuts,
    CommandPalette,
    CompareCoverage,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DiscoverLens {
    #[default]
    Newsstand,
    Featured,
    Popular,
    YouTube,
    Publications,
    Newsletters,
}

impl DiscoverLens {
    pub fn all() -> [Self; 6] {
        [
            Self::Newsstand,
            Self::Featured,
            Self::Popular,
            Self::YouTube,
            Self::Publications,
            Self::Newsletters,
        ]
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::Newsstand => "✦ Newsstand",
            Self::Featured => "★ Featured",
            Self::Popular => "▲ Most Popular",
            Self::YouTube => "▶ YouTube Creators",
            Self::Publications => "Publications",
            Self::Newsletters => "Newsletters & Blogs",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsTab {
    Reading,
    Feeds,
    Agents,
    Omarchy,
}

pub struct OmafeedsApp {
    pub focus_handle: FocusHandle,
    pub storage: Arc<Mutex<Storage>>,
    pub theme: OmarchyTheme,
    pub settings: UserSettings,
    pub agents: Vec<AgentInfo>,

    pub nav: NavTarget,
    pub view_mode: PresentationMode,
    pub sort_order: SortOrder,
    pub unread_only: bool,
    pub focus_mode: bool,
    pub search_query: String,

    pub feeds: Vec<Feed>,
    pub feed_sparklines: HashMap<i64, Vec<usize>>,
    pub breaking_pulse_until: Option<Instant>,
    pub clipped_block_keys: HashSet<String>,
    pub quick_peek_article_id: Option<i64>,
    pub triage: Option<TriageSession>,
    pub collapsed_categories: HashSet<String>,
    pub pending_delete_feed_id: Option<i64>,
    pub articles: Vec<Article>,
    pub article_page_limit: usize,
    pub article_list_end: bool,
    pub selected_article_id: Option<i64>,
    pub related_articles_cache: Option<(i64, Vec<RelatedArticle>)>,
    pub counts: SmartCounts,
    pub subscribed_urls: HashSet<String>,

    // Discover & Catalog
    pub catalog_entries: Vec<CatalogEntry>,
    pub catalog_total_count: usize,
    pub catalog_categories: Vec<(String, usize)>,
    pub selected_catalog_category: String,
    pub discover_lens: DiscoverLens,
    pub youtube_no_shorts: bool,
    pub agent_search_results: Vec<CatalogEntry>,
    pub discover_busy: Option<String>,

    // AI workflows
    pub ai_busy: Option<String>,
    pub ai_ephemeral_title: Option<String>,
    pub ai_ephemeral_output: Option<String>,
    pub ai_ephemeral_article_id: Option<i64>,
    pub ai_ephemeral_agent: Option<String>,
    pub digests: Vec<DigestRecord>,
    pub selected_digest_id: Option<i64>,
    pub brief_window: BriefWindow,
    pub brief_scope: BriefScope,
    pub digest_busy: bool,
    pub show_digest_history: bool,
    pub show_breaking_wire: bool,
    pub show_reader_ai_bar: bool,
    pub return_to_briefing: bool,
    pub breaking_articles: Vec<Article>,

    // Living Storylines
    pub storylines: Vec<Storyline>,
    pub selected_storyline_id: Option<i64>,
    pub storylines_busy: bool,
    pub storylines_window_days: i64,
    pub storylines_filter_pinned: bool,
    pub return_to_storylines: bool,
    pub return_to_research: bool,
    pub storylines_list_scroll: ScrollHandle,
    pub storylines_timeline_scroll: ScrollHandle,

    // Research projects
    pub research_projects: Vec<ResearchProject>,
    pub selected_research_project_id: Option<i64>,
    pub research_subjects: Vec<ResearchSubject>,
    pub research_edges: Vec<ProjectEdge>,
    pub research_records: Vec<ResearchRecord>,
    pub research_clips: Vec<ResearchClip>,
    pub research_draft: Option<ProjectDraft>,
    pub research_summary: String,
    pub research_selected_subject_id: Option<i64>,
    pub research_source_article_id: Option<i64>,
    pub research_relation: String,
    pub research_arm_link: bool,
    pub research_busy: bool,
    /// True while the model is splitting the post, before web research starts.
    pub research_reading: bool,
    pub research_lens: ResearchLens,
    pub research_dossier: Option<InvestigationDossier>,
    pub research_local_context: LocalArchiveContext,
    pub investigation_busy: bool,
    pub expanded_claim_indices: HashSet<usize>,
    pub research_scroll: ScrollHandle,

    // Compare Coverage (local Ground News)
    pub coverage_cache: HashMap<String, CoverageComparison>,
    pub cached_coverage_keys: HashSet<String>,
    pub active_coverage_story: Option<BriefStory>,
    pub active_coverage_key: Option<String>,
    pub coverage_busy_key: Option<String>,
    pub coverage_error: Option<String>,

    // Cross-feed bridges & tensions (rendered from memory)
    pub sense_cache: HashMap<String, CrossFeedSense>,
    pub sense_busy_key: Option<String>,
    pub sense_error: Option<String>,

    // Cached local image paths (None = fetch in flight / unavailable)
    pub image_paths: HashMap<String, Option<PathBuf>>,
    /// Feeds whose homepage was already checked for a site icon this session.
    pub site_icon_attempted: HashSet<i64>,
    /// Feeds already checked for a transparent header logo this session.
    pub logo_attempted: HashSet<i64>,
    /// Classified header logos keyed by URL. None means the file was inspected and rejected.
    pub source_logos: HashMap<String, Option<HeaderLogo>>,

    // Full-article reader mode state
    pub full_fetch_busy: HashSet<i64>,
    pub full_fetch_errors: HashMap<i64, String>,
    pub full_fetch_auto_attempted: HashSet<i64>,
    pub show_rss_fallback_ids: HashSet<i64>,
    // Floating PiP video playback (embedded libmpv corner player + external mpv window fallback)
    pub video_player: Arc<Mutex<VideoPlayer>>,
    pub embedded_video: Arc<Mutex<Option<EmbeddedVideoSession>>>,
    pub embedded_video_url: Option<String>,
    pub embedded_video_state: EmbeddedVideoSnapshot,
    pub embedded_video_expanded: bool,
    pub playing_video_url: Option<String>,
    pub playing_video_title: Option<String>,
    pub playing_video_provider: VideoProvider,
    pub video_session_seq: u64,

    // Modals & notifications
    pub active_modal: Option<ActiveModal>,
    pub context_menu: Option<ContextMenuState>,
    pub nav_history: NavHistory,
    pub settings_tab: SettingsTab,
    pub bar_plugin_status: BarPluginStatus,
    pub bar_plugin_busy: bool,
    pub feed_health: Vec<FeedHealthReport>,
    pub health_filter: Option<FeedHealthStatus>,
    pub repairing_feed_ids: HashSet<i64>,
    pub refreshing: bool,
    pub add_feed_busy: bool,
    pub status_message: Option<String>,
    pub error_message: Option<String>,

    // Reusable TextInputs
    pub search_input: Entity<TextInput>,
    pub ai_ask_input: Entity<TextInput>,
    pub discover_input: Entity<TextInput>,
    pub add_feed_url_input: Entity<TextInput>,
    pub add_feed_category_input: Entity<TextInput>,
    pub custom_agent_input: Entity<TextInput>,
    pub opml_path_input: Entity<TextInput>,
    pub palette_input: Entity<TextInput>,

    // Command Palette state
    pub palette_items: Vec<PaletteItem>,
    pub palette_results: Vec<PaletteMatch>,
    pub palette_selected: usize,
    pub palette_scroll: ScrollHandle,
    pub mute_keyword_input: Entity<TextInput>,
    pub watchlist_topic_input: Entity<TextInput>,
    pub research_title_input: Entity<TextInput>,
    pub research_subject_input: Entity<TextInput>,

    // Scroll handles
    pub sidebar_scroll: ScrollHandle,
    pub list_scroll: ScrollHandle,
    pub reader_scroll: ScrollHandle,
    pub discover_scroll: ScrollHandle,
    pub discover_cats_scroll: ScrollHandle,
    pub digest_scroll: ScrollHandle,
    pub breaking_wire_scroll: ScrollHandle,
    pub health_scroll: ScrollHandle,
    pub settings_scroll: ScrollHandle,
    pub coverage_scroll: ScrollHandle,
    pub quick_peek_scroll: ScrollHandle,

    // Single-instance IPC server guard (cleans up Unix socket on exit)
    _ipc_guard: Option<IpcServerGuard>,
}

#[derive(Debug, Clone, Default)]
pub struct LaunchOptions {
    pub initial_view: Option<PresentationMode>,
    pub initial_nav: Option<NavTarget>,
    pub initial_modal: Option<ActiveModal>,
    pub initial_article_id: Option<i64>,
}

impl OmafeedsApp {
    pub fn new(opts: LaunchOptions, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let storage = Storage::open_default().unwrap_or_else(|e| {
            log::error!("Failed opening default SQLite DB ({e}), using in-memory fallback");
            Storage::open_in_memory().expect("in-memory sqlite")
        });
        let first_run = storage.seed_defaults_if_first_run().unwrap_or(false);
        let storage = Arc::new(Mutex::new(storage));

        let theme = OmarchyTheme::load_live();
        let settings = UserSettings::load();
        let agents = discover_agents();

        let make_input = |placeholder: &'static str, cx: &mut Context<Self>| {
            let t = theme.clone();
            cx.new(|cx| {
                let mut input = TextInput::new(placeholder, cx);
                input.apply_theme(&t);
                input
            })
        };

        let search_input = make_input("Search articles (/)…", cx);
        let ai_ask_input = make_input("Ask Omarchy agent about this article…", cx);
        let discover_input = make_input("Search 170+ feeds, #tags, or enter any topic for your agent…", cx);
        let add_feed_url_input = make_input("https://example.com or RSS/Atom URL…", cx);
        let add_feed_category_input = make_input("Category (e.g. Tech & Engineering)", cx);
        let custom_agent_input = make_input("e.g. my-agent --prompt {prompt}", cx);
        let opml_path_input = make_input("~/Downloads/subscriptions.opml", cx);
        let palette_input = make_input(
            "Type a command, feed, category, article, or catalog feed…",
            cx,
        );
        let mute_keyword_input = make_input("Add keyword or phrase to mute (Enter)…", cx);
        let watchlist_topic_input = make_input("Add topic to watch & highlight (Enter)…", cx);
        let research_title_input = make_input("New research project…", cx);
        let research_subject_input = make_input("Add a subject or topic…", cx);

        if !settings.custom_agent_command.is_empty() {
            let cmd = settings.custom_agent_command.clone();
            custom_agent_input.update(cx, |input, cx| input.set_text(cmd, cx));
        }

        // Subscribe to TextInput events.
        cx.subscribe_in(&search_input, window, |this, _, event, window, cx| {
            match event {
                TextInputEvent::Changed(q) | TextInputEvent::Submit(q) => {
                    this.search_query = q.clone();
                    this.article_page_limit = ARTICLE_PAGE_SIZE;
                    this.reload_articles(cx);
                }
                TextInputEvent::Escape => {
                    this.focus_handle.focus(window, cx);
                }
            }
        })
        .detach();

        cx.subscribe_in(&ai_ask_input, window, |this, _, event, window, cx| {
            match event {
                TextInputEvent::Submit(q) => {
                    let trimmed = q.trim().to_string();
                    if !trimmed.is_empty() {
                        this.run_ai_on_selected(AiActionKind::Ask(trimmed), cx);
                        this.ai_ask_input.update(cx, |inp, cx| inp.clear(window, cx));
                    }
                }
                TextInputEvent::Escape => {
                    this.focus_handle.focus(window, cx);
                }
                TextInputEvent::Changed(_) => {}
            }
        })
        .detach();

        cx.subscribe_in(&discover_input, window, |this, _, event, window, cx| {
            match event {
                TextInputEvent::Submit(q) => {
                    let trimmed = q.trim().to_string();
                    if !trimmed.is_empty() {
                        this.search_discover_with_agent(trimmed, false, cx);
                    }
                }
                TextInputEvent::Escape => {
                    this.focus_handle.focus(window, cx);
                }
                TextInputEvent::Changed(_) => {
                    this.reload_catalog(cx);
                }
            }
        })
        .detach();

        cx.subscribe_in(&add_feed_url_input, window, |this, _, event, window, cx| {
            match event {
                TextInputEvent::Submit(_) => {
                    this.submit_add_feed(cx);
                }
                TextInputEvent::Escape => {
                    this.active_modal = None;
                    this.focus_handle.focus(window, cx);
                    cx.notify();
                }
                TextInputEvent::Changed(_) => {}
            }
        })
        .detach();

        cx.subscribe_in(&add_feed_category_input, window, |this, _, event, window, cx| {
            match event {
                TextInputEvent::Submit(_) => {
                    this.submit_add_feed(cx);
                }
                TextInputEvent::Escape => {
                    this.active_modal = None;
                    this.focus_handle.focus(window, cx);
                    cx.notify();
                }
                TextInputEvent::Changed(_) => {}
            }
        })
        .detach();

        cx.subscribe_in(&custom_agent_input, window, |this, _, event, window, cx| {
            match event {
                TextInputEvent::Changed(val) | TextInputEvent::Submit(val) => {
                    this.settings.custom_agent_command = val.clone();
                    let _ = this.settings.save();
                    cx.notify();
                }
                TextInputEvent::Escape => {
                    this.focus_handle.focus(window, cx);
                    cx.notify();
                }
            }
        })
        .detach();

        cx.subscribe_in(&opml_path_input, window, |this, _, event, window, cx| {
            match event {
                TextInputEvent::Submit(val) => {
                    this.import_opml_from_path(val.trim(), cx);
                }
                TextInputEvent::Escape => {
                    this.focus_handle.focus(window, cx);
                    cx.notify();
                }
                TextInputEvent::Changed(_) => {}
            }
        })
        .detach();

        cx.subscribe_in(&palette_input, window, |this, _, event, window, cx| {
            match event {
                TextInputEvent::Changed(q) => {
                    this.update_palette_filter(q, cx);
                }
                TextInputEvent::Submit(_) => {
                    this.palette_confirm_selected(window, cx);
                }
                TextInputEvent::Escape => {
                    this.close_command_palette(window, cx);
                }
            }
        })
        .detach();

        cx.subscribe_in(&mute_keyword_input, window, |this, _, event, window, cx| {
            match event {
                TextInputEvent::Submit(val) => {
                    this.add_mute_keyword(val, cx);
                    this.mute_keyword_input.update(cx, |i, cx| i.clear(window, cx));
                }
                TextInputEvent::Escape => {
                    this.focus_handle.focus(window, cx);
                    cx.notify();
                }
                TextInputEvent::Changed(_) => {}
            }
        })
        .detach();

        cx.subscribe_in(&watchlist_topic_input, window, |this, _, event, window, cx| {
            match event {
                TextInputEvent::Submit(val) => {
                    this.add_watchlist_topic(val, cx);
                    this.watchlist_topic_input.update(cx, |i, cx| i.clear(window, cx));
                }
                TextInputEvent::Escape => {
                    this.focus_handle.focus(window, cx);
                    cx.notify();
                }
                TextInputEvent::Changed(_) => {}
            }
        })
        .detach();

        cx.subscribe_in(&research_title_input, window, |this, _, event, window, cx| {
            match event {
                TextInputEvent::Submit(_) => {
                    this.create_research_project_from_input(window, cx);
                }
                TextInputEvent::Escape => {
                    this.focus_handle.focus(window, cx);
                    cx.notify();
                }
                TextInputEvent::Changed(_) => {}
            }
        })
        .detach();

        cx.subscribe_in(&research_subject_input, window, |this, _, event, window, cx| {
            match event {
                TextInputEvent::Submit(_) => {
                    this.add_research_subject_from_input(window, cx);
                }
                TextInputEvent::Escape => {
                    this.focus_handle.focus(window, cx);
                    cx.notify();
                }
                TextInputEvent::Changed(_) => {}
            }
        })
        .detach();

        let focus_handle = cx.focus_handle();
        focus_handle.focus(window, cx);

        let initial_nav = opts.initial_nav.unwrap_or(NavTarget::AiBriefing);
        let initial_unread_only = settings.unread_only_default;
        let mut initial_entry = NavEntry::new(initial_nav.clone());
        initial_entry.unread_only = initial_unread_only;

        let mut app = Self {
            focus_handle,
            storage,
            theme,
            view_mode: opts.initial_view.unwrap_or(settings.default_view),
            sort_order: settings.sort_order,
            unread_only: initial_unread_only,
            focus_mode: false,
            settings,
            agents,
            nav: initial_nav,
            search_query: String::new(),
            feeds: Vec::new(),
            feed_sparklines: HashMap::new(),
            breaking_pulse_until: None,
            clipped_block_keys: HashSet::new(),
            quick_peek_article_id: None,
            triage: None,
            collapsed_categories: HashSet::new(),
            pending_delete_feed_id: None,
            articles: Vec::new(),
            article_page_limit: ARTICLE_PAGE_SIZE,
            article_list_end: false,
            selected_article_id: None,
            related_articles_cache: None,
            counts: SmartCounts::default(),
            subscribed_urls: HashSet::new(),
            catalog_entries: Vec::new(),
            catalog_total_count: 0,
            catalog_categories: Vec::new(),
            selected_catalog_category: "All".into(),
            discover_lens: DiscoverLens::Newsstand,
            youtube_no_shorts: false,
            agent_search_results: Vec::new(),
            discover_busy: None,
            ai_busy: None,
            ai_ephemeral_title: None,
            ai_ephemeral_output: None,
            ai_ephemeral_article_id: None,
            ai_ephemeral_agent: None,
            digests: Vec::new(),
            selected_digest_id: None,
            brief_window: BriefWindow::Today,
            brief_scope: BriefScope::AllFeeds,
            digest_busy: false,
            show_digest_history: false,
            show_breaking_wire: true,
            show_reader_ai_bar: false,
            return_to_briefing: false,
            breaking_articles: Vec::new(),
            storylines: Vec::new(),
            selected_storyline_id: None,
            storylines_busy: false,
            storylines_window_days: DEFAULT_STORYLINES_WINDOW_DAYS,
            storylines_filter_pinned: false,
            return_to_storylines: false,
            return_to_research: false,
            storylines_list_scroll: ScrollHandle::new(),
            storylines_timeline_scroll: ScrollHandle::new(),
            research_projects: Vec::new(),
            selected_research_project_id: None,
            research_subjects: Vec::new(),
            research_edges: Vec::new(),
            research_records: Vec::new(),
            research_clips: Vec::new(),
            research_draft: None,
            research_summary: String::new(),
            research_selected_subject_id: None,
            research_source_article_id: None,
            research_relation: "context".into(),
            research_arm_link: false,
            research_busy: false,
            research_reading: false,
            research_lens: ResearchLens::Claims,
            research_dossier: None,
            research_local_context: LocalArchiveContext::default(),
            investigation_busy: false,
            expanded_claim_indices: HashSet::from([0]),
            research_scroll: ScrollHandle::new(),
            coverage_cache: HashMap::new(),
            cached_coverage_keys: HashSet::new(),
            active_coverage_story: None,
            active_coverage_key: None,
            coverage_busy_key: None,
            coverage_error: None,
            sense_cache: HashMap::new(),
            sense_busy_key: None,
            sense_error: None,
            image_paths: HashMap::new(),
            site_icon_attempted: HashSet::new(),
            logo_attempted: HashSet::new(),
            source_logos: HashMap::new(),
            full_fetch_busy: HashSet::new(),
            full_fetch_errors: HashMap::new(),
            full_fetch_auto_attempted: HashSet::new(),
            show_rss_fallback_ids: HashSet::new(),
            video_player: Arc::new(Mutex::new(VideoPlayer::new())),
            embedded_video: Arc::new(Mutex::new(None)),
            embedded_video_url: None,
            embedded_video_state: EmbeddedVideoSnapshot::default(),
            embedded_video_expanded: false,
            playing_video_url: None,
            playing_video_title: None,
            playing_video_provider: VideoProvider::YouTube,
            video_session_seq: 0,
            active_modal: opts.initial_modal,
            context_menu: None,
            nav_history: NavHistory::new(initial_entry),
            settings_tab: SettingsTab::Reading,
            bar_plugin_status: BarPluginStatus::default(),
            bar_plugin_busy: false,
            feed_health: Vec::new(),
            health_filter: None,
            repairing_feed_ids: HashSet::new(),
            refreshing: false,
            add_feed_busy: false,
            status_message: None,
            error_message: None,
            search_input,
            ai_ask_input,
            discover_input,
            add_feed_url_input,
            add_feed_category_input,
            custom_agent_input,
            opml_path_input,
            palette_input,
            palette_items: Vec::new(),
            palette_results: Vec::new(),
            palette_selected: 0,
            palette_scroll: ScrollHandle::new(),
            mute_keyword_input,
            watchlist_topic_input,
            research_title_input,
            research_subject_input,
            sidebar_scroll: ScrollHandle::new(),
            list_scroll: ScrollHandle::new(),
            reader_scroll: ScrollHandle::new(),
            discover_scroll: ScrollHandle::new(),
            discover_cats_scroll: ScrollHandle::new(),
            digest_scroll: ScrollHandle::new(),
            breaking_wire_scroll: ScrollHandle::new(),
            health_scroll: ScrollHandle::new(),
            settings_scroll: ScrollHandle::new(),
            coverage_scroll: ScrollHandle::new(),
            quick_peek_scroll: ScrollHandle::new(),
            _ipc_guard: None,
        };

        app.reload_all_from_db(cx);
        let hydrated = app.current_nav_entry();
        app.nav_history.replace_current(hydrated);
        app.start_theme_watcher(cx);
        app.start_ipc_listener(window, cx);
        app.start_auto_refresh_loop(cx);
        cx.background_executor()
            .spawn(async {
                let _ = crate::images::prune_image_cache_if_needed(250 * 1024 * 1024);
            })
            .detach();

        if let Some(article_id) = opts.initial_article_id {
            app.open_article_deep_link(article_id, window, cx);
        }

        // Fetch feeds automatically on first launch, when empty, or when feeds are stale.
        // A fresh Daily edition is generated from the Morning Brief timer or the Refresh button.
        if first_run || app.counts.all == 0 || app.feeds_are_stale() {
            app.refresh_all_feeds(cx);
        }

        app
    }

    pub fn active_agent_label(&self) -> String {
        match resolve_active_agent(&self.settings) {
            Ok((id, _)) => id,
            Err(_) => "none".into(),
        }
    }

    pub fn selected_article(&self) -> Option<&Article> {
        let id = self.selected_article_id?;
        self.articles.iter().find(|a| a.id == id)
    }

    fn apply_theme_to_inputs(&self, cx: &mut Context<Self>) {
        let t = self.theme.clone();
        for inp in [
            &self.search_input,
            &self.ai_ask_input,
            &self.discover_input,
            &self.add_feed_url_input,
            &self.add_feed_category_input,
            &self.custom_agent_input,
            &self.opml_path_input,
            &self.palette_input,
            &self.mute_keyword_input,
            &self.watchlist_topic_input,
            &self.research_title_input,
            &self.research_subject_input,
        ] {
            inp.update(cx, |input, cx| {
                input.apply_theme(&t);
                cx.notify();
            });
        }
    }

    fn start_theme_watcher(&self, cx: &mut Context<Self>) {
        let (tx, rx) = mpsc::channel::<OmarchyTheme>();
        spawn_theme_watcher(tx);
        let rx = Arc::new(Mutex::new(rx));

        cx.spawn(async move |this, cx| {
            loop {
                let rx_clone = rx.clone();
                let next_theme = cx
                    .background_executor()
                    .spawn(async move {
                        let guard = rx_clone.lock().ok()?;
                        guard.recv().ok()
                    })
                    .await;

                let Some(new_theme) = next_theme else {
                    break;
                };

                let updated = this.update(cx, |app, cx| {
                    app.theme = new_theme;
                    app.apply_theme_to_inputs(cx);
                    cx.notify();
                });
                if updated.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    pub(crate) fn sync_bar_status(&self) {
        if let Ok(db) = self.storage.lock() {
            let _ = refresh_bar_status_file_with_settings(&db, &self.settings);
        }
    }

    fn start_ipc_listener(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (tx, rx) = mpsc::channel::<IpcCommand>();
        match spawn_ipc_server(tx) {
            Ok(guard) => self._ipc_guard = Some(guard),
            Err(err) => {
                log::warn!("Single-instance IPC server unavailable: {err}");
                return;
            }
        }
        let rx = Arc::new(Mutex::new(rx));

        cx.spawn_in(window, async move |this, cx| {
            loop {
                let rx_clone = rx.clone();
                let next_cmd = cx
                    .background_executor()
                    .spawn(async move {
                        let guard = rx_clone.lock().ok()?;
                        guard.recv().ok()
                    })
                    .await;

                let Some(cmd) = next_cmd else {
                    break;
                };

                let updated = this.update_in(cx, |app, window, cx| {
                    app.handle_ipc_command(cmd, window, cx);
                });
                if updated.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    fn handle_ipc_command(
        &mut self,
        cmd: IpcCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match cmd {
            IpcCommand::OpenArticle { article_id } => {
                self.open_article_deep_link(article_id, window, cx);
            }
            IpcCommand::OpenNav { nav } => {
                self.active_modal = None;
                let target = match nav.as_str() {
                    "briefing" => NavTarget::AiBriefing,
                    "storylines" => NavTarget::Storylines,
                    "discover" => NavTarget::Discover,
                    "research" => NavTarget::Research,
                    "unread" => NavTarget::Unread,
                    "starred" => NavTarget::Starred,
                    "read_later" => NavTarget::ReadLater,
                    _ => NavTarget::AllArticles,
                };
                self.select_nav(target, cx);
                self.focus_app_window(window, cx);
            }
            IpcCommand::Focus => {
                self.focus_app_window(window, cx);
            }
        }
    }

    pub fn open_article_deep_link(
        &mut self,
        article_id: i64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.active_modal = None;
        self.context_menu = None;
        self.nav = NavTarget::AllArticles;
        self.unread_only = false;
        self.search_query.clear();
        self.search_input.update(cx, |inp, cx| inp.clear(window, cx));
        self.reload_articles(cx);

        if !self.articles.iter().any(|a| a.id == article_id)
            && let Ok(db) = self.storage.lock()
            && let Ok(Some(article)) = db.get_article_by_id(article_id)
        {
            self.articles.insert(0, article);
        }

        if self.articles.iter().any(|a| a.id == article_id) {
            self.select_article(article_id, cx);
        }
        self.focus_app_window(window, cx);
    }

    fn focus_app_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.activate(true);
        window.activate_window();
        self.focus_handle.focus(window, cx);
        if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some() {
            let _ = std::process::Command::new("hyprctl")
                .args(["dispatch", "focuswindow", "class:omafeeds"])
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn();
        }
        cx.notify();
    }

    fn start_auto_refresh_loop(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                let Ok(mins) = this.read_with(cx, |app, _| app.settings.refresh_interval_minutes)
                else {
                    break;
                };
                let sleep_secs = if mins == 0 { 60 } else { u64::from(mins) * 60 };
                cx.background_executor()
                    .timer(Duration::from_secs(sleep_secs))
                    .await;
                let Ok(should_refresh) = this.read_with(cx, |app, _| {
                    app.settings.refresh_interval_minutes > 0 && !app.refreshing
                }) else {
                    break;
                };
                if should_refresh {
                    let _ = this.update(cx, |app, cx| {
                        app.refresh_all_feeds(cx);
                    });
                }
            }
        })
        .detach();
    }

    pub fn reload_all_from_db(&mut self, cx: &mut Context<Self>) {
        let muted = &self.settings.mute_keywords;
        if let Ok(db) = self.storage.lock() {
            self.subscribed_urls = db.subscribed_urls().unwrap_or_default();
            self.digests = db.list_digests(15).unwrap_or_default();
            if self.selected_digest_id.is_none() {
                self.selected_digest_id = self.digests.first().map(|d| d.id);
            }
            self.breaking_articles = db.latest_distinct_sources(25).unwrap_or_default();
            if !muted.is_empty() {
                self.breaking_articles
                    .retain(|article| !crate::signals::is_article_muted(article, muted));
            }
            self.feed_health = db.list_feed_health().unwrap_or_default();
            self.feed_sparklines = db.feed_activity_sparklines(7).unwrap_or_default();
            self.cached_coverage_keys = db.list_cached_coverage_keys().unwrap_or_default();
            self.storylines = db.list_storylines().unwrap_or_default();
            self.research_projects = db.list_research_projects().unwrap_or_default();
            if self
                .selected_storyline_id
                .is_none_or(|id| !self.storylines.iter().any(|s| s.id == id))
            {
                self.selected_storyline_id = self.storylines.first().map(|s| s.id);
            }
        }
        let sense_window = self
            .selected_digest_id
            .and_then(|id| self.digests.iter().find(|digest| digest.id == id))
            .map(|digest| digest.window)
            .unwrap_or(self.brief_window);
        self.load_sense_for_window(sense_window);
        self.reload_articles(cx);
        self.reload_catalog(cx);
        self.sync_bar_status();
        self.backfill_site_icons(cx);
        self.backfill_source_logos(cx);
    }

    pub fn reload_articles(&mut self, cx: &mut Context<Self>) {
        let muted = &self.settings.mute_keywords;
        let prev_selected = self
            .selected_article_id
            .and_then(|id| self.articles.iter().find(|a| a.id == id).cloned());
        if let Ok(db) = self.storage.lock() {
            let fetched = match db.query_articles_filtered(
                &self.nav,
                self.unread_only,
                &self.search_query,
                muted,
                self.sort_order,
                self.article_page_limit + 1,
            ) {
                Ok(rows) => rows,
                Err(err) => {
                    log::warn!("article query failed: {err}");
                    Vec::new()
                }
            };
            self.article_list_end = fetched.len() <= self.article_page_limit;
            self.articles = fetched.into_iter().take(self.article_page_limit).collect();
            // When reading an article inside Unread / unread-only mode, keep it pinned
            // across background auto-refreshes so reading isn't yanked away mid-paragraph.
            if (self.nav == NavTarget::Unread || self.unread_only)
                && self.search_query.is_empty()
                && let Some(active) = prev_selected
                && !self.articles.iter().any(|a| a.id == active.id)
                && let Ok(Some(fresh)) = db.get_article_by_id(active.id)
                && !crate::signals::is_article_muted(&fresh, muted)
            {
                self.articles.insert(0, fresh);
            }
            if let Ok((counts, feeds)) = db.filtered_library(muted) {
                self.counts = counts;
                self.feeds = feeds;
            }
        }

        // Preserve selection if still visible; in split views pick the first article automatically.
        let still_present = self
            .selected_article_id
            .is_some_and(|id| self.articles.iter().any(|a| a.id == id));
        if !still_present {
            let library_view = !matches!(
                self.nav,
                NavTarget::AiBriefing
                    | NavTarget::Storylines
                    | NavTarget::Discover
                    | NavTarget::Research
            );
            self.selected_article_id = if library_view
                && matches!(
                    self.view_mode,
                    PresentationMode::TitleOnly | PresentationMode::Magazine
                ) {
                self.articles.first().map(|a| a.id)
            } else {
                None
            };
        }

        if let Some(id) = self.selected_article_id
            && self
                .related_articles_cache
                .as_ref()
                .map(|(cached_id, _)| *cached_id)
                != Some(id)
        {
            self.refresh_related_articles_cache(id);
        }
        self.promote_cached_site_icons();
        if self.settings.show_thumbnails {
            self.prefetch_visible_images(cx);
            self.prefetch_selected_article_media(cx);
        }
        self.prefetch_site_marks(cx);
        cx.notify();
    }

    pub(crate) fn refresh_related_articles_cache(&mut self, article_id: i64) {
        let hits = self
            .storage
            .lock()
            .ok()
            .and_then(|db| db.find_related_articles(article_id, 5).ok())
            .unwrap_or_default();
        self.related_articles_cache = Some((article_id, hits));
    }

    pub fn reload_catalog(&mut self, cx: &mut Context<Self>) {
        let filter_query = self.discover_input.read(cx).text();
        if let Ok(db) = self.storage.lock() {
            self.catalog_categories = db.list_catalog_categories().unwrap_or_default();
            self.catalog_total_count = self.catalog_categories.iter().map(|(_, c)| *c).sum();
            let cat = if self.selected_catalog_category == "All" {
                None
            } else {
                Some(self.selected_catalog_category.as_str())
            };
            self.catalog_entries = db.list_catalog(cat, &filter_query).unwrap_or_default();
            self.subscribed_urls = db.subscribed_urls().unwrap_or_default();
        }
        cx.notify();
    }

    pub fn prefetch_visible_images(&mut self, cx: &mut Context<Self>) {
        let mut to_fetch = Vec::new();
        let mut to_warm = Vec::new();
        for article in self.articles.iter().take(self.article_page_limit.min(120)) {
            if let Some(url) = article.full_image_url.as_ref().or(article.image_url.as_ref()) {
                if let Some(Some(existing)) = self.image_paths.get(url) {
                    if peek_cached_cover_accent_hex(existing).is_none() {
                        to_warm.push(existing.clone());
                    }
                    continue;
                }
                if self.image_paths.contains_key(url) {
                    continue;
                }
                if let Some(cached) = cached_path_for(url) {
                    if peek_cached_cover_accent_hex(&cached).is_none() {
                        to_warm.push(cached.clone());
                    }
                    self.image_paths.insert(url.clone(), Some(cached));
                } else {
                    self.image_paths.insert(url.clone(), None);
                    to_fetch.push(url.clone());
                }
            }
        }
        // Also prefetch hero/top-story images for the currently selected Daily Brief edition.
        if let Some(digest) = self
            .selected_digest_id
            .and_then(|id| self.digests.iter().find(|d| d.id == id))
            .or_else(|| self.digests.first())
            && let Some(edition) = DailyBriefEdition::from_digest_content(&digest.content)
        {
            let brief_urls = edition
                .lead_story
                .iter()
                .chain(edition.top_stories.iter())
                .filter_map(|s| s.image_url.as_ref());
            for url in brief_urls {
                if let Some(Some(existing)) = self.image_paths.get(url) {
                    if peek_cached_cover_accent_hex(existing).is_none() {
                        to_warm.push(existing.clone());
                    }
                    continue;
                }
                if self.image_paths.contains_key(url) {
                    continue;
                }
                if let Some(cached) = cached_path_for(url) {
                    if peek_cached_cover_accent_hex(&cached).is_none() {
                        to_warm.push(cached.clone());
                    }
                    self.image_paths.insert(url.clone(), Some(cached));
                } else {
                    self.image_paths.insert(url.clone(), None);
                    to_fetch.push(url.clone());
                }
            }
        }
        if !to_warm.is_empty() {
            cx.spawn(async move |this, cx| {
                let warmed = cx
                    .background_executor()
                    .spawn(async move {
                        let mut any = false;
                        for path in to_warm.into_iter().take(48) {
                            if warm_cover_accent_hex(&path).is_some() {
                                any = true;
                            }
                        }
                        any
                    })
                    .await;
                if warmed {
                    let _ = this.update(cx, |_, cx| cx.notify());
                }
            })
            .detach();
        }
        if to_fetch.is_empty() {
            return;
        }
        self.spawn_parallel_image_fetches(to_fetch, cx);
    }

    fn spawn_parallel_image_fetches(&self, urls: Vec<String>, cx: &mut Context<Self>) {
        // Fetch images in bounded parallel batches of 4 so slow hosts never serialize the queue.
        cx.spawn(async move |this, cx| {
            for batch in urls.chunks(4) {
                let batch_urls = batch.to_vec();
                let results = cx
                    .background_executor()
                    .spawn(async move {
                        std::thread::scope(|scope| {
                            let handles: Vec<_> = batch_urls
                                .into_iter()
                                .map(|url| {
                                    scope.spawn(move || {
                                        let path = fetch_image_cached(&url);
                                        if let Some(ref p) = path {
                                            warm_cover_accent_hex(p);
                                            warm_icon_ink(p);
                                        }
                                        (url, path)
                                    })
                                })
                                .collect();
                            handles
                                .into_iter()
                                .filter_map(|h| h.join().ok())
                                .collect::<Vec<_>>()
                        })
                    })
                    .await;
                let mut any = false;
                let _ = this.update(cx, |app, cx| {
                    for (url, path) in results {
                        if let Some(p) = path {
                            app.note_source_logo_file(&url, &p);
                            app.image_paths.insert(url, Some(p));
                            any = true;
                        }
                    }
                    if any {
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    pub fn current_nav_entry(&self) -> NavEntry {
        NavEntry {
            nav: self.nav.clone(),
            selected_article_id: self.selected_article_id,
            selected_digest_id: self.selected_digest_id,
            brief_scope: self.brief_scope.clone(),
            brief_window: self.brief_window,
            selected_catalog_category: self.selected_catalog_category.clone(),
            unread_only: self.unread_only,
        }
    }

    pub fn record_nav_history(&mut self) {
        let entry = self.current_nav_entry();
        self.nav_history.push(entry);
    }

    pub fn navigate_back(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(entry) = self.nav_history.go_back() else {
            return false;
        };
        self.apply_nav_entry(entry, cx);
        true
    }

    pub fn navigate_forward(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(entry) = self.nav_history.go_forward() else {
            return false;
        };
        self.apply_nav_entry(entry, cx);
        true
    }

    fn apply_nav_entry(&mut self, entry: NavEntry, cx: &mut Context<Self>) {
        self.context_menu = None;
        self.pending_delete_feed_id = None;
        self.error_message = None;
        self.return_to_briefing = false;
        self.return_to_storylines = false;
        self.return_to_research = false;
        self.nav = entry.nav;
        self.unread_only = entry.unread_only;
        self.brief_scope = entry.brief_scope;
        self.brief_window = entry.brief_window;
        self.selected_digest_id = entry.selected_digest_id;
        self.selected_catalog_category = entry.selected_catalog_category;
        if matches!(
            self.nav,
            NavTarget::AiBriefing | NavTarget::Storylines | NavTarget::Discover | NavTarget::Research
        ) {
            self.focus_mode = false;
        }
        self.selected_article_id = entry.selected_article_id;
        self.reload_articles(cx);
        if let Some(article_id) = entry.selected_article_id {
            let mut exists = self.articles.iter().any(|a| a.id == article_id);
            if !exists
                && let Ok(db) = self.storage.lock()
                && let Ok(Some(article)) = db.get_article_by_id(article_id)
            {
                self.articles.insert(0, article);
                exists = true;
            }
            self.selected_article_id = exists.then_some(article_id);
            if exists {
                self.refresh_related_articles_cache(article_id);
            }
        }
        if self.nav == NavTarget::Discover {
            self.reload_catalog(cx);
        }
        if self.nav == NavTarget::Research {
            self.reload_research_projects(cx);
        }
        self.reader_scroll.set_offset(point(px(0.0), px(0.0)));
        cx.notify();
    }

    pub fn handle_mouse_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.triage.is_some() {
            self.close_triage(cx);
            return;
        }
        if self.context_menu.take().is_some()
            || self.pending_delete_feed_id.take().is_some()
            || self.quick_peek_article_id.take().is_some()
        {
            cx.notify();
            return;
        }
        if self.active_modal.is_some() {
            self.active_modal = None;
            self.focus_handle.focus(window, cx);
            cx.notify();
            return;
        }
        if !self.navigate_back(cx) && self.focus_mode {
            self.focus_mode = false;
            cx.notify();
        }
    }

    pub fn handle_mouse_forward(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if self.context_menu.take().is_some() {
            cx.notify();
            return;
        }
        if self.active_modal.is_some()
            || self.quick_peek_article_id.is_some()
            || self.triage.is_some()
        {
            return;
        }
        self.navigate_forward(cx);
    }

    pub fn select_nav(&mut self, target: NavTarget, cx: &mut Context<Self>) {
        self.context_menu = None;
        self.pending_delete_feed_id = None;
        self.return_to_briefing = false;
        self.return_to_storylines = false;
        self.return_to_research = false;
        if target == NavTarget::Research
            && !matches!(
                self.nav,
                NavTarget::AiBriefing
                    | NavTarget::Storylines
                    | NavTarget::Discover
                    | NavTarget::Research
            )
            && let Some(article_id) = self.selected_article_id
        {
            self.research_source_article_id = Some(article_id);
        }
        self.nav = target;
        self.focus_mode = false;
        self.error_message = None;
        self.selected_article_id = None;
        self.article_page_limit = ARTICLE_PAGE_SIZE;
        self.list_scroll.set_offset(point(px(0.0), px(0.0)));
        self.reader_scroll.set_offset(point(px(0.0), px(0.0)));
        self.reload_articles(cx);
        if self.nav == NavTarget::Discover {
            self.discover_scroll.set_offset(point(px(0.0), px(0.0)));
            self.reload_catalog(cx);
        }
        if self.nav == NavTarget::Research {
            self.reload_research_projects(cx);
        }
        self.record_nav_history();
    }

    pub fn toggle_focus_mode(&mut self, cx: &mut Context<Self>) {
        if self.focus_mode {
            self.focus_mode = false;
            cx.notify();
            return;
        }
        if !matches!(
            self.nav,
            NavTarget::AiBriefing
                | NavTarget::Storylines
                | NavTarget::Discover
                | NavTarget::Research
        ) && self.selected_article_id.is_none()
        {
            self.selected_article_id = self.articles.first().map(|a| a.id);
            if let Some(id) = self.selected_article_id {
                self.refresh_related_articles_cache(id);
            }
        }
        self.focus_mode = true;
        cx.notify();
    }

    pub fn set_view_mode(&mut self, mode: PresentationMode, cx: &mut Context<Self>) {
        self.focus_mode = false;
        self.view_mode = mode;
        self.list_scroll.set_offset(point(px(0.0), px(0.0)));
        self.settings.default_view = mode;
        let _ = self.settings.save();
        if matches!(mode, PresentationMode::TitleOnly | PresentationMode::Magazine)
            && self.selected_article_id.is_none()
        {
            self.selected_article_id = self.articles.first().map(|a| a.id);
            if let Some(id) = self.selected_article_id {
                self.refresh_related_articles_cache(id);
            }
        } else if mode == PresentationMode::Cards {
            self.selected_article_id = None;
        }
        cx.notify();
    }

    pub fn select_article(&mut self, article_id: i64, cx: &mut Context<Self>) {
        self.context_menu = None;
        let changed = self.selected_article_id != Some(article_id);
        self.selected_article_id = Some(article_id);
        if changed {
            self.reader_scroll.set_offset(point(px(0.0), px(0.0)));
            self.refresh_related_articles_cache(article_id);
        }
        let mut should_auto_fetch = false;
        if let Some(idx) = self.articles.iter().position(|a| a.id == article_id) {
            if self.settings.mark_read_on_open && !self.articles[idx].is_read {
                self.articles[idx].is_read = true;
                if let Some(b) = self.breaking_articles.iter_mut().find(|a| a.id == article_id) {
                    b.is_read = true;
                }
                let muted = &self.settings.mute_keywords;
                if let Ok(db) = self.storage.lock() {
                    let _ = db.set_article_read(article_id, true);
                    if let Ok((counts, feeds)) = db.filtered_library(muted) {
                        self.counts = counts;
                        self.feeds = feeds;
                    }
                    let _ = refresh_bar_status_file(&db);
                }
            }
            if self.settings.auto_fetch_full_articles
                && !self.full_fetch_auto_attempted.contains(&article_id)
                && is_likely_truncated_teaser(&self.articles[idx])
            {
                should_auto_fetch = true;
            }
        }
        self.record_nav_history();
        if self.settings.show_thumbnails {
            self.prefetch_selected_article_media(cx);
        }
        if should_auto_fetch {
            self.full_fetch_auto_attempted.insert(article_id);
            self.fetch_full_article_for(article_id, false, cx);
        } else {
            cx.notify();
        }
    }

    pub fn prefetch_selected_article_media(&mut self, cx: &mut Context<Self>) {
        let Some(article) = self.selected_article().cloned() else {
            return;
        };
        let blocks = parse_content_blocks(
            article.effective_content_html(),
            article.effective_content_text(),
            Some(&article.url),
        );
        let urls: Vec<String> = blocks
            .into_iter()
            .filter_map(|block| match block {
                ContentBlock::Video {
                    thumbnail_url: Some(u),
                    ..
                } => Some(u),
                ContentBlock::Image { url, .. } => Some(url),
                _ => None,
            })
            .collect();
        self.prefetch_image_urls(urls, cx);
    }

    pub fn prefetch_image_urls(&mut self, urls: Vec<String>, cx: &mut Context<Self>) {
        if !self.settings.show_thumbnails {
            return;
        }
        self.enqueue_image_fetches(urls, cx);
    }

    /// Points cached site icons at their files. A `None` map entry means a fetch was started,
    /// and it must not keep hiding an icon that has since been saved.
    fn promote_cached_site_icons(&mut self) {
        let pending: Vec<String> = self
            .feeds
            .iter()
            .filter_map(|feed| {
                let url = usable_site_icon_url(feed.icon_url.as_deref())?;
                match self.image_paths.get(url) {
                    Some(Some(_)) => None,
                    _ => Some(url.to_string()),
                }
            })
            .collect();
        for url in pending {
            if let Some(path) = cached_path_for(&url) {
                self.image_paths.insert(url, Some(path));
            }
        }
    }

    /// Loads feed logos into the image cache. This stays on even when article thumbnails are hidden.
    pub fn prefetch_site_marks(&mut self, cx: &mut Context<Self>) {
        let mut urls = Vec::new();
        let mut seen = HashSet::new();
        for feed in &self.feeds {
            if let Some(url) = usable_site_icon_url(feed.icon_url.as_deref())
                && seen.insert(url.to_string())
            {
                urls.push(url.to_string());
            }
            if let Some(url) = usable_site_icon_url(feed.logo_url.as_deref())
                && seen.insert(url.to_string())
            {
                urls.push(url.to_string());
            }
        }
        self.enqueue_image_fetches(urls, cx);
        self.prepare_source_logos();
    }

    /// Finds a transparent PNG logo for the reading header. Each feed is tried once per session.
    pub fn backfill_source_logos(&mut self, cx: &mut Context<Self>) {
        let jobs: Vec<(i64, String, Option<String>)> = self
            .feeds
            .iter()
            .filter_map(|feed| {
                if self.logo_attempted.contains(&feed.id) {
                    return None;
                }
                if usable_site_icon_url(feed.logo_url.as_deref()).is_some() {
                    return None;
                }
                let page = if !feed.site_url.trim().is_empty() {
                    feed.site_url.clone()
                } else {
                    feed.url.clone()
                };
                if page.starts_with("http://") || page.starts_with("https://") {
                    Some((feed.id, page, feed.icon_url.clone()))
                } else {
                    None
                }
            })
            .collect();
        if jobs.is_empty() {
            return;
        }
        for (id, _, _) in &jobs {
            self.logo_attempted.insert(*id);
        }
        let storage = self.storage.clone();
        let muted = self.settings.mute_keywords.clone();
        cx.spawn(async move |this, cx| {
            let found = cx
                .background_executor()
                .spawn(async move { discover_transparent_logos(jobs) })
                .await;
            let _ = this.update(cx, |app, cx| {
                let mut changed = false;
                if let Ok(db) = storage.lock() {
                    for (id, url) in &found {
                        if db.set_feed_logo_if_empty(*id, url).unwrap_or(false) {
                            changed = true;
                        }
                    }
                    if changed
                        && let Ok((_, feeds)) = db.filtered_library(&muted)
                    {
                        app.feeds = feeds;
                    }
                }
                if changed {
                    app.prefetch_site_marks(cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Finds a homepage icon for feeds that do not have one yet. Each feed is tried once per session.
    pub fn backfill_site_icons(&mut self, cx: &mut Context<Self>) {
        let jobs: Vec<(i64, String)> = self
            .feeds
            .iter()
            .filter_map(|feed| {
                if self.site_icon_attempted.contains(&feed.id) {
                    return None;
                }
                if usable_site_icon_url(feed.icon_url.as_deref()).is_some() {
                    return None;
                }
                let page = if !feed.site_url.trim().is_empty() {
                    feed.site_url.clone()
                } else {
                    feed.url.clone()
                };
                if page.starts_with("http://") || page.starts_with("https://") {
                    Some((feed.id, page))
                } else {
                    None
                }
            })
            .collect();
        if jobs.is_empty() {
            return;
        }
        for (id, _) in &jobs {
            self.site_icon_attempted.insert(*id);
        }
        let storage = self.storage.clone();
        let muted = self.settings.mute_keywords.clone();
        cx.spawn(async move |this, cx| {
            let found = cx
                .background_executor()
                .spawn(async move { discover_site_icons(jobs) })
                .await;
            let _ = this.update(cx, |app, cx| {
                let mut changed = false;
                if let Ok(db) = storage.lock() {
                    for (id, url) in &found {
                        if db.set_feed_icon_if_empty(*id, url).unwrap_or(false) {
                            changed = true;
                        }
                    }
                    if changed
                        && let Ok((_, feeds)) = db.filtered_library(&muted)
                    {
                        app.feeds = feeds;
                    }
                }
                if changed {
                    app.prefetch_site_marks(cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn enqueue_image_fetches(&mut self, urls: Vec<String>, cx: &mut Context<Self>) {
        let mut to_fetch = Vec::new();
        let mut to_warm = Vec::new();
        for url in urls {
            if let Some(Some(existing)) = self.image_paths.get(&url) {
                to_warm.push(existing.clone());
                continue;
            }
            if let Some(cached) = cached_path_for(&url) {
                to_warm.push(cached.clone());
                self.image_paths.insert(url, Some(cached));
            } else if !self.image_paths.contains_key(&url) {
                self.image_paths.insert(url.clone(), None);
                to_fetch.push(url);
            }
        }
        if !to_warm.is_empty() {
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .spawn(async move {
                        for path in to_warm.into_iter().take(48) {
                            warm_cover_accent_hex(&path);
                            warm_icon_ink(&path);
                        }
                    })
                    .await;
                let _ = this.update(cx, |_, cx| cx.notify());
            })
            .detach();
        }
        if to_fetch.is_empty() {
            return;
        }
        self.spawn_parallel_image_fetches(to_fetch, cx);
    }

    pub fn play_video_pip(
        &mut self,
        url: String,
        title: Option<String>,
        provider: VideoProvider,
        cx: &mut Context<Self>,
    ) {
        self.play_video_with_mode(url, title, provider, self.settings.video_pip_mode, None, cx);
    }

    pub fn play_video_with_mode(
        &mut self,
        url: String,
        title: Option<String>,
        provider: VideoProvider,
        mode: VideoPipMode,
        start_secs: Option<f64>,
        cx: &mut Context<Self>,
    ) {
        self.stop_video_silent(cx);

        let clean_title = title
            .clone()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| format!("{} Video", provider.label()));
        self.playing_video_title = Some(clean_title.clone());
        self.playing_video_provider = provider;

        // Try in-app corner player via libmpv when EmbeddedCorner mode is active.
        if mode == VideoPipMode::EmbeddedCorner && has_embedded_libmpv() {
            let backends = detect_video_backends();
            let needs_ytdl = !matches!(provider, VideoProvider::Direct);
            if needs_ytdl && backends.yt_dlp.is_none() {
                self.open_article_in_browser(&url, cx);
                self.status_message = Some(
                    "yt-dlp not found — opened video in browser (install yt-dlp for in-app PiP)"
                        .into(),
                );
                cx.notify();
                return;
            }
            let (w, h) = if self.embedded_video_expanded {
                (560, 315)
            } else {
                (416, 234)
            };
            self.video_session_seq = self.video_session_seq.wrapping_add(1).max(1);
            let session_id = self.video_session_seq;
            match EmbeddedVideoSession::start(
                session_id,
                url.clone(),
                clean_title.clone(),
                provider,
                w,
                h,
                backends.yt_dlp,
                start_secs,
            ) {
                Ok(session) => {
                    if let Ok(mut slot) = self.embedded_video.lock() {
                        *slot = Some(session);
                    }
                    self.embedded_video_url = Some(url.clone());
                    self.playing_video_url = Some(url.clone());
                    self.embedded_video_state = EmbeddedVideoSnapshot {
                        loading: true,
                        ..Default::default()
                    };
                    self.error_message = None;
                    self.status_message = Some(format!(
                        "Playing {} in {} corner",
                        provider.label(),
                        self.settings.video_pip_corner.label()
                    ));
                    cx.notify();

                    let holder = self.embedded_video.clone();
                    cx.spawn(async move |this, cx| {
                        let mut last_seq = 0u64;
                        let mut last_ui_tick = Instant::now();
                        loop {
                            cx.background_executor()
                                .timer(Duration::from_millis(33))
                                .await;
                            let snap = holder
                                .lock()
                                .ok()
                                .and_then(|g| {
                                    g.as_ref()
                                        .filter(|s| s.id == session_id)
                                        .map(|s| s.snapshot())
                                });
                            let Some(snap) = snap else {
                                break;
                            };
                            let frame_changed = snap.frame_seq != last_seq;
                            let ended = snap.ended;
                            if frame_changed || ended || last_ui_tick.elapsed() >= Duration::from_millis(250) {
                                last_seq = snap.frame_seq;
                                last_ui_tick = Instant::now();
                                let updated = this.update(cx, |app, cx| {
                                    if app.video_session_seq != session_id {
                                        return;
                                    }
                                    // Drop superseded GPU texture so video frames never leak VRAM.
                                    if frame_changed
                                        && let Some(old) = app.embedded_video_state.frame.take()
                                    {
                                        cx.drop_image(old, None);
                                    }
                                    if ended {
                                        if let Some(old) = snap.frame.clone() {
                                            cx.drop_image(old, None);
                                        }
                                        if let Ok(mut slot) = app.embedded_video.lock() {
                                            *slot = None;
                                        }
                                        app.embedded_video_url = None;
                                        app.playing_video_url = None;
                                        app.embedded_video_state = EmbeddedVideoSnapshot::default();
                                        if let Some(err) = snap.error {
                                            app.error_message = Some(format!(
                                                "In-app video failed ({err}) — try Separate Window or Browser ↗"
                                            ));
                                        }
                                    } else {
                                        app.embedded_video_state = snap;
                                    }
                                    cx.notify();
                                });
                                if updated.is_err() || ended {
                                    break;
                                }
                            }
                        }
                    })
                    .detach();
                    return;
                }
                Err(_) => {
                    // Fall through to external mpv window if libmpv init fails.
                }
            }
        }

        // External separate-window mpv playback.
        let corner = self.settings.video_pip_corner;
        let outcome = match self.video_player.lock() {
            Ok(mut player) => {
                player.play_in_corner(&url, Some(clean_title.as_str()), provider, corner, start_secs)
            }
            Err(_) => LaunchOutcome::FallbackToBrowser {
                reason: "Video player unavailable — opened in browser".into(),
            },
        };

        match outcome {
            LaunchOutcome::Launched {
                playback_id,
                url: playing_url,
            } => {
                self.playing_video_url = Some(playing_url.clone());
                self.error_message = None;
                self.status_message = Some(format!(
                    "Loading {} in separate PiP window (mpv)…",
                    provider.label()
                ));
                cx.notify();

                let player = self.video_player.clone();
                cx.spawn(async move |this, cx| {
                    loop {
                        cx.background_executor()
                            .timer(Duration::from_millis(400))
                            .await;
                        let player_bg = player.clone();
                        let poll = cx
                            .background_executor()
                            .spawn(async move {
                                player_bg
                                    .lock()
                                    .map(|mut p| p.poll_status(playback_id))
                                    .unwrap_or(PlaybackPoll::NotActive)
                            })
                            .await;
                        match poll {
                            PlaybackPoll::Running => continue,
                            PlaybackPoll::ExitedCleanly => {
                                let _ = this.update(cx, |app, cx| {
                                    if app.playing_video_url.as_deref() == Some(playing_url.as_str())
                                        && app.embedded_video_url.is_none()
                                    {
                                        app.playing_video_url = None;
                                    }
                                    cx.notify();
                                });
                                break;
                            }
                            PlaybackPoll::ExitedWithError(msg) => {
                                let _ = this.update(cx, |app, cx| {
                                    if app.playing_video_url.as_deref() == Some(playing_url.as_str())
                                        && app.embedded_video_url.is_none()
                                    {
                                        app.playing_video_url = None;
                                    }
                                    app.error_message = Some(format!(
                                        "PiP playback failed ({msg}) — use Browser ↗ fallback"
                                    ));
                                    cx.notify();
                                });
                                break;
                            }
                            PlaybackPoll::NotActive => break,
                        }
                    }
                })
                .detach();
            }
            LaunchOutcome::FallbackToBrowser { reason } => {
                self.playing_video_url = None;
                self.open_article_in_browser(&url, cx);
                self.status_message = Some(reason);
                cx.notify();
            }
        }
    }

    pub(crate) fn stop_video_silent(&mut self, cx: &mut Context<Self>) {
        self.video_session_seq = self.video_session_seq.wrapping_add(1).max(1);
        if let Ok(mut slot) = self.embedded_video.lock()
            && let Some(session) = slot.take()
        {
            session.stop_detached();
        }
        if let Some(old) = self.embedded_video_state.frame.take() {
            cx.drop_image(old, None);
        }
        self.embedded_video_state = EmbeddedVideoSnapshot::default();
        self.embedded_video_url = None;
        if let Ok(mut player) = self.video_player.lock() {
            player.stop_detached();
        }
        self.playing_video_url = None;
    }

    pub fn stop_video_pip(&mut self, cx: &mut Context<Self>) {
        self.stop_video_silent(cx);
        self.status_message = Some("Stopped PiP video".into());
        cx.notify();
    }

    pub fn toggle_embedded_video_pause(&mut self, cx: &mut Context<Self>) {
        if let Ok(slot) = self.embedded_video.lock()
            && let Some(session) = slot.as_ref()
        {
            session.send(EmbeddedVideoCommand::TogglePause);
            self.embedded_video_state.paused = !self.embedded_video_state.paused;
            cx.notify();
        }
    }

    pub fn toggle_embedded_video_mute(&mut self, cx: &mut Context<Self>) {
        if let Ok(slot) = self.embedded_video.lock()
            && let Some(session) = slot.as_ref()
        {
            session.send(EmbeddedVideoCommand::ToggleMute);
            self.embedded_video_state.muted = !self.embedded_video_state.muted;
            cx.notify();
        }
    }

    pub fn seek_embedded_video(&mut self, delta_secs: f64, cx: &mut Context<Self>) {
        if let Ok(slot) = self.embedded_video.lock()
            && let Some(session) = slot.as_ref()
        {
            session.send(EmbeddedVideoCommand::SeekRelative(delta_secs));
            self.embedded_video_state.position_secs =
                (self.embedded_video_state.position_secs + delta_secs).max(0.0);
            cx.notify();
        }
    }

    pub fn seek_embedded_video_abs(&mut self, target_secs: f64, cx: &mut Context<Self>) {
        let clamped = target_secs.max(0.0);
        if let Ok(slot) = self.embedded_video.lock()
            && let Some(session) = slot.as_ref()
        {
            session.send(EmbeddedVideoCommand::SeekAbsolute(clamped));
            self.embedded_video_state.position_secs = clamped;
            cx.notify();
        }
    }

    pub fn toggle_embedded_video_size(&mut self, cx: &mut Context<Self>) {
        self.embedded_video_expanded = !self.embedded_video_expanded;
        let (w, h) = if self.embedded_video_expanded {
            (560, 315)
        } else {
            (416, 234)
        };
        if let Ok(slot) = self.embedded_video.lock()
            && let Some(session) = slot.as_ref()
        {
            session.send(EmbeddedVideoCommand::Resize(w, h));
        }
        cx.notify();
    }

    pub fn set_video_pip_corner(&mut self, corner: PipCorner, cx: &mut Context<Self>) {
        self.settings.video_pip_corner = corner;
        let _ = self.settings.save();
        cx.notify();
    }

    pub fn pop_out_embedded_video(&mut self, cx: &mut Context<Self>) {
        let Some(url) = self.embedded_video_url.clone() else {
            return;
        };
        let title = self.playing_video_title.clone();
        let provider = self.playing_video_provider;
        let resume_pos = self.embedded_video_state.position_secs;
        self.play_video_with_mode(
            url,
            title,
            provider,
            VideoPipMode::ExternalWindow,
            Some(resume_pos),
            cx,
        );
    }

    pub fn dock_external_video_in_app(&mut self, cx: &mut Context<Self>) {
        let Some(url) = self.playing_video_url.clone() else {
            return;
        };
        let title = self.playing_video_title.clone();
        let provider = self.playing_video_provider;
        self.play_video_with_mode(
            url,
            title,
            provider,
            VideoPipMode::EmbeddedCorner,
            None,
            cx,
        );
    }

    pub fn is_breaking_pulse_active(&self) -> bool {
        self.breaking_pulse_until
            .is_some_and(|until| Instant::now() < until)
    }

    pub fn clip_reader_block_to_research(
        &mut self,
        article_id: i64,
        quote: String,
        clip_key: String,
        cx: &mut Context<Self>,
    ) {
        let Some(article) = self.find_article_anywhere(article_id) else {
            return;
        };
        let result = self.storage.lock().ok().and_then(|db| {
            let project_id = if let Some(pid) = self.selected_research_project_id {
                pid
            } else if let Some(first) = self.research_projects.first() {
                first.id
            } else {
                db.create_research_project("Reading Clips").ok()?
            };
            db.clip_quote_to_research(
                project_id,
                article.id,
                &article.title,
                &article.feed_title,
                &article.url,
                &quote,
            )
            .ok()
            .map(|_| project_id)
        });

        match result {
            Some(project_id) => {
                self.clipped_block_keys.insert(clip_key);
                self.selected_research_project_id = Some(project_id);
                if let Ok(db) = self.storage.lock() {
                    self.research_projects = db.list_research_projects().unwrap_or_default();
                }
                let proj_name = self
                    .research_projects
                    .iter()
                    .find(|p| p.id == project_id)
                    .map(|p| p.title.clone())
                    .unwrap_or_else(|| "Research".into());
                self.status_message = Some(format!("Clipped highlight to Research: {proj_name}"));
            }
            None => {
                self.error_message = Some("Could not save highlight to Research".into());
            }
        }
        cx.notify();
    }

    pub fn run_ai_action_for(
        &mut self,
        article_id: i64,
        action: AiActionKind,
        cx: &mut Context<Self>,
    ) {
        if let Some(article) = self.find_article_anywhere(article_id) {
            self.run_ai_on_article(article, action, cx);
        }
    }

    pub fn open_quick_peek(&mut self, article_id: i64, cx: &mut Context<Self>) {
        if let Some(article) = self.find_article_anywhere(article_id) {
            if let Some(url) = article.full_image_url.or(article.image_url) {
                self.enqueue_image_fetches(vec![url], cx);
            }
            self.quick_peek_scroll.set_offset(point(px(0.0), px(0.0)));
            self.quick_peek_article_id = Some(article_id);
            cx.notify();
        }
    }

    pub fn open_triage_deck(&mut self, cx: &mut Context<Self>) {
        let muted = &self.settings.mute_keywords;
        let unread = self
            .storage
            .lock()
            .ok()
            .and_then(|db| {
                db.query_articles_filtered(
                    &NavTarget::Unread,
                    true,
                    "",
                    muted,
                    SortOrder::NewestFirst,
                    120,
                )
                .ok()
            })
            .unwrap_or_default();
        let ids: Vec<i64> = unread.iter().map(|a| a.id).collect();
        let prefetch_urls: Vec<String> = unread
            .iter()
            .take(6)
            .filter_map(|article| {
                article
                    .full_image_url
                    .as_ref()
                    .or(article.image_url.as_ref())
                    .cloned()
            })
            .collect();
        if !prefetch_urls.is_empty() {
            self.enqueue_image_fetches(prefetch_urls, cx);
        }
        self.quick_peek_article_id = None;
        self.triage = Some(TriageSession::new(ids));
        cx.notify();
    }

    pub fn close_triage(&mut self, cx: &mut Context<Self>) {
        if self.triage.take().is_some() {
            self.reload_articles(cx);
        }
    }

    pub fn triage_decide(&mut self, decision: TriageDecision, cx: &mut Context<Self>) {
        let Some(article_id) = self.triage.as_ref().and_then(|s| s.current_article_id()) else {
            return;
        };
        let prev = self.find_article_anywhere(article_id);
        let (prev_read, prev_starred, prev_later) = prev
            .as_ref()
            .map(|a| (a.is_read, a.is_starred, a.is_read_later))
            .unwrap_or((false, false, false));

        if self
            .triage
            .as_mut()
            .and_then(|s| s.record_with_prev(decision, prev_read, prev_starred, prev_later))
            .is_none()
        {
            return;
        }

        if decision != TriageDecision::Skipped {
            if let Ok(db) = self.storage.lock() {
                match decision {
                    TriageDecision::Archived => {
                        let _ = db.set_article_read(article_id, true);
                    }
                    TriageDecision::SavedLater => {
                        let _ = db.set_article_read_later(article_id, true);
                        let _ = db.set_article_read(article_id, true);
                    }
                    TriageDecision::Starred => {
                        let _ = db.set_article_starred(article_id, true);
                        let _ = db.set_article_read(article_id, true);
                    }
                    TriageDecision::Skipped => {}
                }
            }
            for a in self
                .articles
                .iter_mut()
                .chain(self.breaking_articles.iter_mut())
            {
                if a.id == article_id {
                    a.is_read = true;
                    if decision == TriageDecision::SavedLater {
                        a.is_read_later = true;
                    }
                    if decision == TriageDecision::Starred {
                        a.is_starred = true;
                    }
                }
            }
            if let Ok(db) = self.storage.lock()
                && let Ok((counts, feeds)) = db.filtered_library(&self.settings.mute_keywords)
            {
                self.counts = counts;
                self.feeds = feeds;
            }
            self.sync_bar_status();
        }

        // Prefetch next upcoming card image.
        if let Some(next_id) = self.triage.as_ref().and_then(|s| s.current_article_id())
            && let Some(next_art) = self.find_article_anywhere(next_id)
            && let Some(url) = next_art.full_image_url.or(next_art.image_url)
        {
            self.enqueue_image_fetches(vec![url], cx);
        }
        cx.notify();
    }

    pub fn triage_undo(&mut self, cx: &mut Context<Self>) {
        let Some(entry) = self.triage.as_mut().and_then(|s| s.undo()) else {
            return;
        };
        if entry.decision != TriageDecision::Skipped {
            if let Ok(db) = self.storage.lock() {
                let _ = db.set_article_read(entry.article_id, entry.prev_is_read);
                let _ = db.set_article_starred(entry.article_id, entry.prev_is_starred);
                let _ = db.set_article_read_later(entry.article_id, entry.prev_is_read_later);
            }
            for a in self
                .articles
                .iter_mut()
                .chain(self.breaking_articles.iter_mut())
            {
                if a.id == entry.article_id {
                    a.is_read = entry.prev_is_read;
                    a.is_starred = entry.prev_is_starred;
                    a.is_read_later = entry.prev_is_read_later;
                }
            }
            if let Ok(db) = self.storage.lock()
                && let Ok((counts, feeds)) = db.filtered_library(&self.settings.mute_keywords)
            {
                self.counts = counts;
                self.feeds = feeds;
            }
            self.sync_bar_status();
        }
        cx.notify();
    }

    pub fn find_article_anywhere(&self, article_id: i64) -> Option<Article> {
        if let Some(a) = self.articles.iter().find(|a| a.id == article_id) {
            return Some(a.clone());
        }
        if let Some(a) = self.breaking_articles.iter().find(|a| a.id == article_id) {
            return Some(a.clone());
        }
        self.storage
            .lock()
            .ok()
            .and_then(|db| db.get_article_by_id(article_id).ok().flatten())
    }

    pub fn fetch_full_article_for(
        &mut self,
        article_id: i64,
        force_refetch: bool,
        cx: &mut Context<Self>,
    ) {
        if self.full_fetch_busy.contains(&article_id) {
            return;
        }
        let Some(article) = self.find_article_anywhere(article_id) else {
            return;
        };

        // If full content is already cached and not forcing a re-fetch, toggle Full / RSS view.
        if article.has_full_content() && !force_refetch {
            if !self.show_rss_fallback_ids.remove(&article_id) {
                self.show_rss_fallback_ids.insert(article_id);
            }
            cx.notify();
            return;
        }

        let url = article.url.clone();
        if !url.starts_with("http://") && !url.starts_with("https://") {
            self.full_fetch_errors.insert(
                article_id,
                "This article does not have a valid HTTP(S) URL to fetch.".into(),
            );
            cx.notify();
            return;
        }

        self.full_fetch_busy.insert(article_id);
        self.full_fetch_errors.remove(&article_id);
        cx.notify();

        let storage = self.storage.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let extracted = fetch_full_article(&url)?;
                    let db = storage
                        .lock()
                        .map_err(|_| anyhow::anyhow!("database lock poisoned"))?;
                    let fetched_at = db.save_article_full_content(
                        article_id,
                        &extracted.content_html,
                        &extracted.content_text,
                        extracted.hero_image_url.as_deref(),
                    )?;
                    Ok::<_, anyhow::Error>((extracted, fetched_at))
                })
                .await;

            let _ = this.update(cx, |app, cx| {
                app.full_fetch_busy.remove(&article_id);
                match result {
                    Ok((extracted, fetched_at)) => {
                        let words = extracted.content_text.split_whitespace().count();
                        let mut imgs_to_prefetch = Vec::new();
                        if let Some(hero) = &extracted.hero_image_url {
                            imgs_to_prefetch.push(hero.clone());
                        }
                        for inline in &extracted.inline_image_urls {
                            imgs_to_prefetch.push(inline.clone());
                        }

                        for list in [&mut app.articles, &mut app.breaking_articles] {
                            if let Some(a) = list.iter_mut().find(|a| a.id == article_id) {
                                a.full_content_html = Some(extracted.content_html.clone());
                                a.full_content_text = Some(extracted.content_text.clone());
                                if extracted.hero_image_url.is_some() {
                                    a.full_image_url = extracted.hero_image_url.clone();
                                    if a.image_url.is_none() {
                                        a.image_url = extracted.hero_image_url.clone();
                                    }
                                }
                                a.full_fetched_at = Some(fetched_at);
                            }
                        }

                        app.show_rss_fallback_ids.remove(&article_id);
                        app.full_fetch_errors.remove(&article_id);
                        app.status_message = Some(format!("Loaded full article ({words} words)"));
                        app.prefetch_image_urls(imgs_to_prefetch, cx);
                    }
                    Err(err) => {
                        app.full_fetch_errors.insert(article_id, err.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn toggle_read_for(&mut self, article_id: i64, cx: &mut Context<Self>) {
        let Some(current) = self.find_article_anywhere(article_id) else {
            return;
        };
        let next = !current.is_read;
        for list in [&mut self.articles, &mut self.breaking_articles] {
            if let Some(a) = list.iter_mut().find(|a| a.id == article_id) {
                a.is_read = next;
            }
        }
        let muted = &self.settings.mute_keywords;
        if let Ok(db) = self.storage.lock() {
            let _ = db.set_article_read(article_id, next);
            if let Ok((counts, feeds)) = db.filtered_library(muted) {
                self.counts = counts;
                self.feeds = feeds;
            }
            let _ = refresh_bar_status_file(&db);
        }
        cx.notify();
    }

    pub fn toggle_star_for(&mut self, article_id: i64, cx: &mut Context<Self>) {
        let muted = &self.settings.mute_keywords;
        if let Ok(db) = self.storage.lock()
            && let Ok(starred) = db.toggle_article_starred(article_id)
        {
            for list in [&mut self.articles, &mut self.breaking_articles] {
                if let Some(a) = list.iter_mut().find(|a| a.id == article_id) {
                    a.is_starred = starred;
                }
            }
            if let Ok((counts, feeds)) = db.filtered_library(muted) {
                self.counts = counts;
                self.feeds = feeds;
            }
            cx.notify();
        }
    }

    pub fn toggle_read_later_for(&mut self, article_id: i64, cx: &mut Context<Self>) {
        let muted = &self.settings.mute_keywords;
        if let Ok(db) = self.storage.lock()
            && let Ok(saved) = db.toggle_article_read_later(article_id)
        {
            for list in [&mut self.articles, &mut self.breaking_articles] {
                if let Some(a) = list.iter_mut().find(|a| a.id == article_id) {
                    a.is_read_later = saved;
                }
            }
            if let Ok((counts, feeds)) = db.filtered_library(muted) {
                self.counts = counts;
                self.feeds = feeds;
            }
            cx.notify();
        }
    }

    pub fn add_mute_keyword(&mut self, raw: &str, cx: &mut Context<Self>) {
        if add_rule(&mut self.settings.mute_keywords, raw) {
            let _ = self.settings.save();
            self.reload_all_from_db(cx);
        }
    }

    pub fn remove_mute_keyword(&mut self, keyword: &str, cx: &mut Context<Self>) {
        if remove_rule(&mut self.settings.mute_keywords, keyword) {
            let _ = self.settings.save();
            self.reload_all_from_db(cx);
        }
    }

    pub fn clear_mute_keywords(&mut self, cx: &mut Context<Self>) {
        if !self.settings.mute_keywords.is_empty() {
            self.settings.mute_keywords.clear();
            let _ = self.settings.save();
            self.reload_all_from_db(cx);
        }
    }

    pub fn add_watchlist_topic(&mut self, raw: &str, cx: &mut Context<Self>) {
        if add_rule(&mut self.settings.watchlist_topics, raw) {
            let _ = self.settings.save();
            cx.notify();
        }
    }

    pub fn remove_watchlist_topic(&mut self, topic: &str, cx: &mut Context<Self>) {
        if remove_rule(&mut self.settings.watchlist_topics, topic) {
            let _ = self.settings.save();
            cx.notify();
        }
    }

    pub fn clear_watchlist_topics(&mut self, cx: &mut Context<Self>) {
        if !self.settings.watchlist_topics.is_empty() {
            self.settings.watchlist_topics.clear();
            let _ = self.settings.save();
            cx.notify();
        }
    }

    pub fn open_article_in_reader(&mut self, article_id: i64, cx: &mut Context<Self>) {
        self.context_menu = None;
        let from_briefing = self.nav == NavTarget::AiBriefing;
        let from_storylines = self.nav == NavTarget::Storylines;
        let from_research = self.nav == NavTarget::Research;
        self.return_to_briefing = from_briefing;
        self.return_to_storylines = from_storylines;
        self.return_to_research = from_research;
        self.nav = NavTarget::AllArticles;
        self.unread_only = false;
        self.search_query.clear();
        self.search_input
            .update(cx, |inp, cx| inp.set_text(String::new(), cx));
        self.article_page_limit = ARTICLE_PAGE_SIZE;
        if self.view_mode == PresentationMode::Post {
            self.view_mode = PresentationMode::Magazine;
        }
        self.reload_articles(cx);

        // Ensure the clicked article is in `self.articles` even when sort_order is OldestFirst
        // or the article falls outside the top-250 slice.
        if !self.articles.iter().any(|a| a.id == article_id)
            && let Ok(db) = self.storage.lock()
            && let Ok(Some(article)) = db.get_article_by_id(article_id)
        {
            self.articles.insert(0, article);
        }

        self.select_article(article_id, cx);
    }

    pub fn open_article_in_browser(&mut self, url: &str, cx: &mut Context<Self>) {
        if url.trim().is_empty() {
            return;
        }
        if let Err(err) = open::that(url) {
            self.error_message = Some(format!("Could not open browser: {err}"));
            cx.notify();
        }
    }

    pub fn middle_click_open_article(
        &mut self,
        article_id: i64,
        url: &str,
        cx: &mut Context<Self>,
    ) {
        self.context_menu = None;
        if self.settings.mark_read_on_open {
            for list in [&mut self.articles, &mut self.breaking_articles] {
                if let Some(a) = list.iter_mut().find(|a| a.id == article_id) {
                    a.is_read = true;
                }
            }
            let muted = &self.settings.mute_keywords;
            if let Ok(db) = self.storage.lock() {
                let _ = db.set_article_read(article_id, true);
                if let Ok((counts, feeds)) = db.filtered_library(muted) {
                    self.counts = counts;
                    self.feeds = feeds;
                }
                let _ = refresh_bar_status_file(&db);
            }
        }
        self.open_article_in_browser(url, cx);
        cx.notify();
    }

    pub fn copy_link(&mut self, url: &str, cx: &mut Context<Self>) {
        if url.trim().is_empty() {
            return;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(url.to_string()));
        self.status_message = Some("Copied link to clipboard".into());
        self.error_message = None;
        cx.notify();
    }

    pub fn mark_nav_read(&mut self, target: &NavTarget, cx: &mut Context<Self>) {
        if let Ok(db) = self.storage.lock()
            && let Ok(changed) = db.mark_all_read(target)
        {
            self.status_message = Some(format!("Marked {changed} articles as read"));
            let _ = refresh_bar_status_file(&db);
        }
        self.reload_all_from_db(cx);
    }

    pub fn mark_all_current_read(&mut self, cx: &mut Context<Self>) {
        if matches!(
            self.nav,
            NavTarget::AiBriefing | NavTarget::Storylines | NavTarget::Discover | NavTarget::Research
        ) {
            self.status_message = Some("This view has no article list to mark read".into());
            cx.notify();
            return;
        }
        let nav = self.nav.clone();
        self.mark_nav_read(&nav, cx);
    }

    pub fn refresh_single_feed(&mut self, feed_id: i64, cx: &mut Context<Self>) {
        let Some(feed) = self.feeds.iter().find(|f| f.id == feed_id).cloned() else {
            return;
        };
        let storage = self.storage.clone();
        self.status_message = Some(format!("Refreshing \"{}\"…", feed.title));
        self.error_message = None;
        cx.notify();

        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let fetched = fetch_and_parse_feed(&feed.url)?;
                    let db = storage
                        .lock()
                        .map_err(|_| anyhow::anyhow!("database lock poisoned"))?;
                    let _ = db.record_feed_fetch_success(
                        feed.id,
                        Some(&fetched.title),
                        Some(&fetched.site_url),
                        Some(&fetched.description),
                        fetched.icon_url.as_deref(),
                    );
                    let added = db.upsert_articles(feed.id, &fetched.articles)?;
                    Ok::<(String, usize), anyhow::Error>((feed.title, added))
                })
                .await;

            let _ = this.update(cx, |app, cx| {
                match result {
                    Ok((title, added)) => {
                        app.status_message =
                            Some(format!("Synced \"{title}\" · {added} new articles"));
                    }
                    Err(err) => {
                        if let Ok(db) = app.storage.lock() {
                            let _ = db.record_feed_fetch_error(feed_id, &err.to_string());
                        }
                        app.error_message = Some(format!("Refresh failed: {err}"));
                    }
                }
                app.reload_all_from_db(cx);
            });
        })
        .detach();
    }

    pub fn delete_feed(&mut self, feed_id: i64, cx: &mut Context<Self>) {
        if let Ok(db) = self.storage.lock() {
            let _ = db.delete_feed(feed_id);
        }
        self.nav_history.prune_feed(feed_id);
        if self.nav == NavTarget::Feed(feed_id) {
            self.nav = NavTarget::AllArticles;
            self.record_nav_history();
        }
        self.status_message = Some("Unsubscribed from feed".into());
        self.reload_all_from_db(cx);
    }

    pub fn reload_feed_health(&mut self, cx: &mut Context<Self>) {
        if let Ok(db) = self.storage.lock() {
            self.feed_health = db.list_feed_health().unwrap_or_default();
        }
        cx.notify();
    }

    pub fn auto_repair_feed(&mut self, feed_id: i64, cx: &mut Context<Self>) {
        if self.repairing_feed_ids.contains(&feed_id) {
            return;
        }
        let Some((title, feed_url, site_url)) = self
            .feed_health
            .iter()
            .find(|r| r.feed_id == feed_id)
            .map(|r| (r.title.clone(), r.url.clone(), r.site_url.clone()))
            .or_else(|| {
                self.feeds
                    .iter()
                    .find(|f| f.id == feed_id)
                    .map(|f| (f.title.clone(), f.url.clone(), f.site_url.clone()))
            })
        else {
            return;
        };

        self.repairing_feed_ids.insert(feed_id);
        self.error_message = None;
        self.status_message = Some(format!("Auto-repairing \"{title}\"…"));
        cx.notify();

        let storage = self.storage.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let fetched = repair_feed_from_site(&feed_url, &site_url)?;
                    let db = storage
                        .lock()
                        .map_err(|_| anyhow::anyhow!("database lock poisoned"))?;
                    db.update_feed_url(
                        feed_id,
                        &fetched.url,
                        Some(&fetched.title),
                        Some(&fetched.site_url),
                        Some(&fetched.description),
                        fetched.icon_url.as_deref(),
                    )?;
                    let added = db.upsert_articles(feed_id, &fetched.articles)?;
                    Ok::<(String, usize), anyhow::Error>((fetched.url, added))
                })
                .await;

            let _ = this.update(cx, |app, cx| {
                app.repairing_feed_ids.remove(&feed_id);
                match result {
                    Ok((new_url, added)) => {
                        app.status_message = Some(format!(
                            "Repaired \"{title}\" → {new_url} ({added} new articles)"
                        ));
                        app.error_message = None;
                    }
                    Err(err) => {
                        if let Ok(db) = app.storage.lock() {
                            let _ = db.record_feed_fetch_error(feed_id, &err.to_string());
                        }
                        app.error_message = Some(format!("Auto-repair failed for \"{title}\": {err}"));
                    }
                }
                app.reload_all_from_db(cx);
            });
        })
        .detach();
    }

    pub fn refresh_all_feeds(&mut self, cx: &mut Context<Self>) {
        if self.refreshing {
            return;
        }
        let feeds_snapshot = self.feeds.clone();
        if feeds_snapshot.is_empty() {
            self.status_message = Some("No subscribed feeds to refresh".into());
            cx.notify();
            return;
        }

        self.refreshing = true;
        self.error_message = None;
        self.status_message = Some(format!("Refreshing {} feeds…", feeds_snapshot.len()));
        cx.notify();

        let storage = self.storage.clone();
        let mute_keywords = self.settings.mute_keywords.clone();
        let watchlist_topics = self.settings.watchlist_topics.clone();
        let notify_watchlist = self.settings.notify_watchlist_on_sync;
        let had_articles_before = self.counts.all > 0;
        cx.spawn(async move |this, cx| {
            let summary = cx
                .background_executor()
                .spawn(async move {
                    let feeds = storage
                        .lock()
                        .map_err(|_| anyhow::anyhow!("database lock poisoned"))?
                        .list_feeds()?;
                    let urls: Vec<String> = feeds.iter().map(|feed| feed.url.clone()).collect();
                    let fetched = fetch_feeds_concurrent(&urls);
                    let db = storage
                        .lock()
                        .map_err(|_| anyhow::anyhow!("database lock poisoned"))?;
                    let synced = persist_feed_fetches(&db, &feeds, fetched)?;
                    drop(db);

                    let mut watchlist_hits = 0usize;
                    if !synced.new_article_ids.is_empty() && !watchlist_topics.is_empty() {
                        let newly_added = storage
                            .lock()
                            .ok()
                            .and_then(|db| db.get_articles_by_ids(&synced.new_article_ids).ok())
                            .unwrap_or_default();
                        let matched: Vec<(&Article, Vec<String>)> = newly_added
                            .iter()
                            .filter_map(|article| {
                                let topics = matched_watchlist_topics(
                                    article,
                                    &watchlist_topics,
                                    &mute_keywords,
                                );
                                if topics.is_empty() {
                                    None
                                } else {
                                    Some((article, topics))
                                }
                            })
                            .collect();
                        watchlist_hits = matched.len();
                        if had_articles_before && notify_watchlist && !matched.is_empty() {
                            dispatch_watchlist_notifications(&matched);
                        }
                    }

                    Ok::<_, anyhow::Error>((synced, watchlist_hits))
                })
                .await;

            let _ = this.update(cx, |app, cx| {
                app.refreshing = false;
                match summary {
                    Ok((synced, watchlist_hits)) => {
                        if synced.new_articles > 0 {
                            app.breaking_pulse_until = Some(Instant::now() + Duration::from_secs(45));
                        }
                        let watch_note = if watchlist_hits > 0 {
                            format!(" · ★ {watchlist_hits} watchlist")
                        } else {
                            String::new()
                        };
                        app.status_message = Some(if synced.failures == 0 {
                            format!(
                                "Synced {} feeds · {} new articles{watch_note}",
                                synced.feeds, synced.new_articles
                            )
                        } else {
                            format!(
                                "Synced {} feeds · {} new · {} failed{watch_note}",
                                synced.feeds, synced.new_articles, synced.failures
                            )
                        });
                    }
                    Err(err) => {
                        app.error_message = Some(format!("Refresh failed: {err}"));
                    }
                }
                app.reload_all_from_db(cx);
            });
        })
        .detach();
    }

    pub fn load_more_articles(&mut self, cx: &mut Context<Self>) {
        if self.article_list_end {
            return;
        }
        self.article_page_limit = self.article_page_limit.saturating_add(ARTICLE_PAGE_SIZE);
        self.reload_articles(cx);
    }

    pub fn catch_up_to_edition(&mut self, cx: &mut Context<Self>) {
        let digest = self
            .selected_digest_id
            .and_then(|id| self.digests.iter().find(|digest| digest.id == id))
            .cloned();
        let Some(digest) = digest else {
            self.error_message = Some("Open a Daily edition before catching up.".into());
            cx.notify();
            return;
        };
        let keep = DailyBriefEdition::from_digest_content(&digest.content)
            .map(|edition| edition_keep_ids(&edition))
            .unwrap_or_default();
        let marked = self
            .storage
            .lock()
            .ok()
            .and_then(|db| db.mark_read_before(digest.created_at, &keep).ok());
        match marked {
            Some(count) => {
                self.status_message = Some(format!(
                    "Caught up · {count} older stories marked read. This edition stays unread."
                ));
                self.error_message = None;
            }
            None => {
                self.error_message = Some("Could not update read state.".into());
            }
        }
        self.reload_all_from_db(cx);
    }

    pub fn submit_add_feed(&mut self, cx: &mut Context<Self>) {
        if self.add_feed_busy {
            return;
        }
        let raw_url = self.add_feed_url_input.read(cx).text().trim().to_string();
        let raw_cat = self
            .add_feed_category_input
            .read(cx)
            .text()
            .trim()
            .to_string();
        if raw_url.is_empty() {
            self.error_message = Some("Enter a feed or website URL".into());
            cx.notify();
            return;
        }
        let category = if raw_cat.is_empty() {
            "General".into()
        } else {
            raw_cat
        };

        self.add_feed_busy = true;
        self.error_message = None;
        self.status_message = Some(format!("Discovering feed at {raw_url}…"));
        cx.notify();

        let storage = self.storage.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let fetched = discover_and_fetch_feed(&raw_url)?;
                    let db = storage
                        .lock()
                        .map_err(|_| anyhow::anyhow!("database lock poisoned"))?;
                    let feed_id = db.add_feed(
                        &fetched.title,
                        &fetched.url,
                        &fetched.site_url,
                        &category,
                        &fetched.description,
                        fetched.icon_url.as_deref(),
                    )?;
                    let added = db.upsert_articles(feed_id, &fetched.articles)?;
                    let _ = db.record_feed_fetch_success(
                        feed_id,
                        Some(&fetched.title),
                        Some(&fetched.site_url),
                        Some(&fetched.description),
                        fetched.icon_url.as_deref(),
                    );
                    Ok::<(i64, String, usize), anyhow::Error>((feed_id, fetched.title, added))
                })
                .await;

            let _ = this.update(cx, |app, cx| {
                app.add_feed_busy = false;
                match result {
                    Ok((feed_id, title, added)) => {
                        app.active_modal = None;
                        app.nav = NavTarget::Feed(feed_id);
                        app.status_message =
                            Some(format!("Subscribed to {title} ({added} articles)"));
                        app.error_message = None;
                        app.reload_all_from_db(cx);
                        app.record_nav_history();
                    }
                    Err(err) => {
                        app.error_message = Some(err.to_string());
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    pub fn subscribe_catalog_entry(&mut self, mut entry: CatalogEntry, cx: &mut Context<Self>) {
        if self.youtube_no_shorts
            && let Some(no_shorts) = crate::catalog::youtube_shorts_free_url(&entry.url)
        {
            entry.url = no_shorts;
        }
        let storage = self.storage.clone();
        self.status_message = Some(format!("Subscribing to {}…", entry.title));
        cx.notify();

        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let fetched = discover_and_fetch_feed(&entry.url);
                    let db = storage
                        .lock()
                        .map_err(|_| anyhow::anyhow!("database lock poisoned"))?;
                    match fetched {
                        Ok(f) => {
                            let id = db.add_feed(
                                if entry.title.is_empty() {
                                    &f.title
                                } else {
                                    &entry.title
                                },
                                &f.url,
                                if f.site_url.is_empty() {
                                    &entry.site_url
                                } else {
                                    &f.site_url
                                },
                                &entry.category,
                                if f.description.is_empty() {
                                    &entry.description
                                } else {
                                    &f.description
                                },
                                f.icon_url.as_deref(),
                            )?;
                            let added = db.upsert_articles(id, &f.articles)?;
                            let _ = db.record_feed_fetch_success(id, None, None, None, None);
                            Ok::<(String, usize), anyhow::Error>((entry.title, added))
                        }
                        Err(err) => {
                            // Still allow adding the feed if offline, recording error transparently.
                            let id = db.add_feed(
                                &entry.title,
                                &entry.url,
                                &entry.site_url,
                                &entry.category,
                                &entry.description,
                                None,
                            )?;
                            let _ = db.record_feed_fetch_error(id, &err.to_string());
                            Ok((entry.title, 0))
                        }
                    }
                })
                .await;

            let _ = this.update(cx, |app, cx| {
                match result {
                    Ok((title, added)) => {
                        app.status_message =
                            Some(format!("Subscribed to {title} ({added} articles fetched)"));
                        app.error_message = None;
                    }
                    Err(err) => {
                        app.error_message = Some(format!("Subscribe failed: {err}"));
                    }
                }
                app.reload_all_from_db(cx);
            });
        })
        .detach();
    }

    pub fn run_ai_on_selected(&mut self, action: AiActionKind, cx: &mut Context<Self>) {
        if self.ai_busy.is_some() {
            return;
        }
        let Some(article) = self.selected_article().cloned() else {
            self.error_message = Some("Select an article first".into());
            cx.notify();
            return;
        };
        self.run_ai_on_article(article, action, cx);
    }

    pub fn run_ai_on_article(
        &mut self,
        article: Article,
        action: AiActionKind,
        cx: &mut Context<Self>,
    ) {
        if self.ai_busy.is_some() {
            return;
        }
        let settings = self.settings.clone();
        let storage = self.storage.clone();
        let agent_label = self.active_agent_label();
        self.ai_busy = Some(format!("Running {} ({})…", action.label(), agent_label));
        self.show_reader_ai_bar = true;
        self.error_message = None;
        cx.notify();

        let article_id = article.id;
        let action_for_ui = action.clone();

        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { run_article_ai_action(&settings, &article, &action) })
                .await;

            let _ = this.update(cx, |app, cx| {
                app.ai_busy = None;
                match result {
                    Ok((agent_id, text)) => {
                        match &action_for_ui {
                            AiActionKind::Summarize => {
                                if let Ok(db) = storage.lock() {
                                    let _ = db.save_article_ai_summary(article_id, &text);
                                }
                                if let Some(a) =
                                    app.articles.iter_mut().find(|a| a.id == article_id)
                                {
                                    a.ai_summary = Some(text.clone());
                                }
                            }
                            AiActionKind::KeyTakeaways => {
                                if let Ok(db) = storage.lock() {
                                    let _ = db.save_article_ai_takeaways(article_id, &text);
                                }
                                if let Some(a) =
                                    app.articles.iter_mut().find(|a| a.id == article_id)
                                {
                                    a.ai_takeaways = Some(text.clone());
                                }
                            }
                            AiActionKind::ExplainAndCritique | AiActionKind::Ask(_) => {
                                app.ai_ephemeral_article_id = Some(article_id);
                                app.ai_ephemeral_title = Some(action_for_ui.label());
                                app.ai_ephemeral_output = Some(text);
                                app.ai_ephemeral_agent = Some(agent_id.clone());
                            }
                        }
                        app.status_message = Some(format!("Completed via Omarchy agent: {agent_id}"));
                    }
                    Err(err) => {
                        app.error_message = Some(err.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn feeds_are_stale(&self) -> bool {
        if self.feeds.is_empty() {
            return false;
        }
        let max_age_mins = i64::from(self.settings.refresh_interval_minutes.max(10));
        let newest_fetch = self.feeds.iter().filter_map(|f| f.last_fetched_at).max();
        match newest_fetch {
            None => true,
            Some(ts) => {
                chrono::Utc::now().signed_duration_since(ts)
                    >= chrono::Duration::minutes(max_age_mins)
            }
        }
    }

    pub fn should_auto_refresh_briefing(&self) -> bool {
        if self.digest_busy
            || self.counts.all == 0
            || resolve_active_agent(&self.settings).is_err()
        {
            return false;
        }
        let Some(latest) = self
            .digests
            .iter()
            .find(|d| d.scope == BriefScope::AllFeeds && d.window == BriefWindow::Today)
        else {
            return true;
        };
        if DailyBriefEdition::from_digest_content(&latest.content).is_none() {
            return true;
        }
        chrono::Utc::now().signed_duration_since(latest.created_at) >= chrono::Duration::hours(2)
    }

    pub fn maybe_auto_refresh_briefing(&mut self, cx: &mut Context<Self>) {
        if self.should_auto_refresh_briefing() {
            self.generate_daily_briefing(cx);
        }
    }

    pub fn set_brief_window(&mut self, window: BriefWindow, cx: &mut Context<Self>) {
        self.brief_window = window;
        self.sense_error = None;
        let fresh_match = self.digests.iter().find(|d| {
            d.scope == self.brief_scope
                && d.window == window
                && chrono::Utc::now().signed_duration_since(d.created_at)
                    < chrono::Duration::hours(2)
        });
        if let Some(existing) = fresh_match {
            self.selected_digest_id = Some(existing.id);
            self.load_sense_for_window(window);
            self.error_message = None;
            self.digest_scroll.set_offset(point(px(0.0), px(0.0)));
            self.record_nav_history();
            cx.notify();
        } else {
            self.record_nav_history();
            self.generate_daily_briefing(cx);
        }
    }

    pub fn brief_category(&mut self, category: String, cx: &mut Context<Self>) {
        self.context_menu = None;
        self.brief_scope = BriefScope::Category(category);
        self.nav = NavTarget::AiBriefing;
        self.focus_mode = false;
        self.error_message = None;
        self.digest_scroll.set_offset(point(px(0.0), px(0.0)));
        self.record_nav_history();
        self.generate_daily_briefing(cx);
    }

    pub fn reset_brief_scope(&mut self, cx: &mut Context<Self>) {
        self.brief_scope = BriefScope::AllFeeds;
        self.error_message = None;
        if let Some(existing) = self
            .digests
            .iter()
            .find(|d| d.scope == BriefScope::AllFeeds && d.window == self.brief_window)
            .or_else(|| self.digests.iter().find(|d| d.scope == BriefScope::AllFeeds))
        {
            self.selected_digest_id = Some(existing.id);
        }
        self.digest_scroll.set_offset(point(px(0.0), px(0.0)));
        self.record_nav_history();
        cx.notify();
    }

    pub fn generate_daily_briefing(&mut self, cx: &mut Context<Self>) {
        if self.digest_busy {
            return;
        }
        let settings = self.settings.clone();
        let storage = self.storage.clone();
        let muted = &self.settings.mute_keywords;
        let scope = self.brief_scope.clone();
        let window = self.brief_window;
        let sample_limit = window.sample_limit();

        let articles = if let Ok(db) = self.storage.lock() {
            let unread: Vec<Article> = db
                .query_articles_for_brief(&scope, window, true, sample_limit)
                .unwrap_or_default()
                .into_iter()
                .filter(|a| !crate::signals::is_article_muted(a, muted))
                .collect();
            if unread.len() >= 8 {
                unread
            } else {
                db.query_articles_for_brief(&scope, window, false, sample_limit)
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|a| !crate::signals::is_article_muted(a, muted))
                    .collect()
            }
        } else {
            Vec::new()
        };

        if articles.is_empty() {
            if !self.refreshing && self.feeds_are_stale() {
                self.status_message =
                    Some("Syncing stale feeds before generating Daily Brief…".into());
                self.refresh_all_feeds(cx);
                return;
            }
            self.error_message = Some(format!(
                "No articles in \"{}\" from {}. Try a wider time window (48h / 7d) or refresh feeds.",
                scope.label(),
                window.label()
            ));
            cx.notify();
            return;
        }

        self.digest_busy = true;
        self.error_message = None;
        self.status_message = Some(format!(
            "Curating {} ({}) brief with {}…",
            scope.label(),
            window.label(),
            self.active_agent_label()
        ));
        cx.notify();

        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let (agent_id, text) =
                        run_scoped_daily_digest(&settings, &articles, &scope, window)?;
                    let title = format!(
                        "{} · {} · {}",
                        scope.label(),
                        window.short_label(),
                        chrono::Local::now().format("%b %d, %H:%M")
                    );
                    let db = storage
                        .lock()
                        .map_err(|_| anyhow::anyhow!("database lock poisoned"))?;
                    let record = db.save_digest_scoped(&title, &text, &agent_id, &scope, window)?;
                    Ok::<DigestRecord, anyhow::Error>(record)
                })
                .await;

            let _ = this.update(cx, |app, cx| {
                app.digest_busy = false;
                match result {
                    Ok(record) => {
                        app.selected_digest_id = Some(record.id);
                        app.status_message = Some(format!(
                            "{} ({}) brief generated by {}",
                            record.scope.label(),
                            record.window.label(),
                            record.agent_name
                        ));
                        app.reload_all_from_db(cx);
                    }
                    Err(err) => {
                        app.error_message = Some(err.to_string());
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    pub fn compare_story_coverage(
        &mut self,
        story: BriefStory,
        force_refresh: bool,
        cx: &mut Context<Self>,
    ) {
        let cache_key = story.coverage_cache_key();
        let ids = story.cluster_article_ids();
        let primary_id = story.article_id;
        let headline = story.headline.clone();

        self.active_coverage_story = Some(story);
        self.active_coverage_key = Some(cache_key.clone());
        self.coverage_error = None;
        self.coverage_scroll.set_offset(point(px(0.0), px(0.0)));
        self.active_modal = Some(ActiveModal::CompareCoverage);

        if !force_refresh {
            if self.coverage_cache.contains_key(&cache_key) {
                cx.notify();
                return;
            }
            if let Ok(db) = self.storage.lock()
                && let Ok(Some(cached)) = db.get_coverage_comparison(&cache_key)
            {
                self.coverage_cache.insert(cache_key.clone(), cached);
                self.cached_coverage_keys.insert(cache_key);
                cx.notify();
                return;
            }
        }

        if self.coverage_busy_key.as_deref() == Some(cache_key.as_str()) {
            cx.notify();
            return;
        }

        let settings = self.settings.clone();
        let storage = self.storage.clone();
        let agent_label = self.active_agent_label();
        self.coverage_busy_key = Some(cache_key.clone());
        self.status_message = Some(format!(
            "Comparing {} sources with {agent_label}…",
            ids.len()
        ));
        cx.notify();

        let key_for_bg = cache_key.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let articles = {
                        let db = storage
                            .lock()
                            .map_err(|_| anyhow::anyhow!("database lock poisoned"))?;
                        db.get_articles_by_ids(&ids)?
                    };
                    let (agent_id, comparison) =
                        run_coverage_comparison(&settings, &headline, &articles)?;
                    if let Ok(db) = storage.lock() {
                        let _ =
                            db.save_coverage_comparison(&key_for_bg, primary_id, &comparison);
                    }
                    Ok::<(String, CoverageComparison), anyhow::Error>((agent_id, comparison))
                })
                .await;

            let _ = this.update(cx, |app, cx| {
                if app.coverage_busy_key.as_deref() == Some(cache_key.as_str()) {
                    app.coverage_busy_key = None;
                }
                match result {
                    Ok((agent_id, comparison)) => {
                        app.coverage_cache.insert(cache_key.clone(), comparison);
                        app.cached_coverage_keys.insert(cache_key);
                        app.coverage_error = None;
                        app.status_message =
                            Some(format!("Coverage compared via {agent_id} (cached)"));
                    }
                    Err(err) => {
                        if app.active_coverage_key.as_deref() == Some(cache_key.as_str()) {
                            app.coverage_error = Some(err.to_string());
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn load_sense_for_window(&mut self, window: BriefWindow) {
        let muted = self.settings.mute_keywords.clone();
        let Ok(db) = self.storage.lock() else {
            return;
        };
        let articles = db
            .query_articles_for_brief(&BriefScope::AllFeeds, window, false, BRIDGE_QUERY_LIMIT)
            .unwrap_or_default();
        drop(db);

        let Ok(candidates) = select_bridge_candidates(&articles, &muted) else {
            return;
        };
        let cache_key = bridges_cache_key(window, &candidates);
        if self.sense_cache.contains_key(&cache_key) {
            return;
        }
        let Ok(db) = self.storage.lock() else {
            return;
        };
        if let Ok(Some(sense)) = db.load_cross_feed_sense(&cache_key) {
            self.sense_cache.insert(cache_key, sense);
        }
    }

    pub fn find_connections(
        &mut self,
        window: BriefWindow,
        force_refresh: bool,
        cx: &mut Context<Self>,
    ) {
        let muted = self.settings.mute_keywords.clone();
        let Ok(db) = self.storage.lock() else {
            self.sense_error = Some("Could not read the library to find connections.".into());
            cx.notify();
            return;
        };
        let articles = db
            .query_articles_for_brief(&BriefScope::AllFeeds, window, false, BRIDGE_QUERY_LIMIT)
            .unwrap_or_default();
        drop(db);

        let candidates = match select_bridge_candidates(&articles, &muted) {
            Ok(candidates) => candidates,
            Err(err) => {
                self.sense_error = Some(err.to_string());
                cx.notify();
                return;
            }
        };
        let cache_key = bridges_cache_key(window, &candidates);

        if !force_refresh {
            if self.sense_cache.contains_key(&cache_key) {
                self.sense_error = None;
                cx.notify();
                return;
            }
            if let Ok(db) = self.storage.lock()
                && let Ok(Some(cached)) = db.load_cross_feed_sense(&cache_key)
            {
                self.sense_cache.insert(cache_key, cached);
                self.sense_error = None;
                cx.notify();
                return;
            }
        }

        if self.sense_busy_key.as_deref() == Some(cache_key.as_str()) {
            cx.notify();
            return;
        }

        let settings = self.settings.clone();
        let storage = self.storage.clone();
        let agent_label = self.active_agent_label();
        self.sense_busy_key = Some(cache_key.clone());
        self.sense_error = None;
        self.status_message = Some(format!(
            "Finding connections across feeds with {agent_label}…"
        ));
        cx.notify();

        let key_for_bg = cache_key.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let (agent_id, sense) =
                        run_cross_feed_synthesis(&settings, window, &candidates)?;
                    if let Ok(db) = storage.lock() {
                        let _ = db.save_cross_feed_sense(&sense);
                    }
                    Ok::<(String, CrossFeedSense), anyhow::Error>((agent_id, sense))
                })
                .await;

            let _ = this.update(cx, |app, cx| {
                if app.sense_busy_key.as_deref() == Some(key_for_bg.as_str()) {
                    app.sense_busy_key = None;
                }
                match result {
                    Ok((agent_id, sense)) => {
                        let key = sense.cache_key.clone();
                        app.sense_cache.insert(key, sense);
                        app.sense_error = None;
                        app.status_message =
                            Some(format!("Connections found via {agent_id} (cached)"));
                    }
                    Err(err) => {
                        app.sense_error = Some(err.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn sync_community_directories(&mut self, cx: &mut Context<Self>) {
        if self.discover_busy.is_some() {
            return;
        }
        let storage = self.storage.clone();
        self.discover_busy = Some("Syncing free community OPML directories into local cache…".into());
        self.error_message = None;
        cx.notify();

        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let (entries, ok_sources, fail_sources) = fetch_community_directories();
                    let total_fetched = entries.len();
                    let inserted = if let Ok(db) = storage.lock() {
                        db.upsert_catalog_entries(&entries).unwrap_or(0)
                    } else {
                        0
                    };
                    (total_fetched, inserted, ok_sources, fail_sources)
                })
                .await;

            let _ = this.update(cx, |app, cx| {
                app.discover_busy = None;
                let (total_fetched, inserted, ok_sources, fail_sources) = result;
                if ok_sources == 0 {
                    app.error_message = Some(
                        "Could not reach community OPML directories. Check your internet connection."
                            .into(),
                    );
                } else {
                    app.status_message = Some(format!(
                        "Cached {total_fetched} directory feeds ({inserted} new) from {ok_sources} free OPML lists{}",
                        if fail_sources > 0 {
                            format!(" ({fail_sources} unreachable)")
                        } else {
                            String::new()
                        }
                    ));
                }
                app.reload_catalog(cx);
            });
        })
        .detach();
    }

    pub fn search_discover_with_agent(
        &mut self,
        query: String,
        force_agent: bool,
        cx: &mut Context<Self>,
    ) {
        if self.discover_busy.is_some() {
            return;
        }
        let settings = self.settings.clone();
        let storage = self.storage.clone();
        let agent_label = self.active_agent_label();

        self.discover_busy = Some(if force_agent {
            format!("Searching feeds for \"{query}\" with {agent_label}…")
        } else {
            format!("Checking local directory cache & verifying feeds for \"{query}\"…")
        });
        self.error_message = None;
        cx.notify();

        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    // Cache-first: verify matching local directory entries concurrently before spending AI tokens.
                    if !force_agent
                        && let Ok(cached) = storage
                            .lock()
                            .ok()
                            .map(|db| db.list_catalog(None, &query))
                            .transpose()
                            .map(|opt| opt.unwrap_or_default())
                        && cached.len() >= 3
                    {
                        let candidates: Vec<CatalogEntry> = cached.into_iter().take(8).collect();
                        let (live, dead) = if settings.auto_verify_agent_feeds {
                            verify_catalog_entries_parallel(candidates)
                        } else {
                            (candidates, Vec::new())
                        };
                        if let Ok(db) = storage.lock() {
                            if !dead.is_empty() {
                                let _ = db.delete_catalog_urls(&dead);
                            }
                            if !live.is_empty() {
                                let _ = db.upsert_catalog_entries(&live);
                            }
                        }
                        if live.len() >= 3 {
                            return Ok::<(String, Vec<CatalogEntry>, usize), anyhow::Error>((
                                "cache".into(),
                                live.into_iter().take(6).collect(),
                                dead.len(),
                            ));
                        }
                    }

                    let (agent_id, entries) = search_feeds_with_agent(&settings, &query, 6)?;
                    if let Ok(db) = storage.lock() {
                        let _ = db.upsert_catalog_entries(&entries);
                    }
                    Ok::<(String, Vec<CatalogEntry>, usize), anyhow::Error>((agent_id, entries, 0))
                })
                .await;

            let _ = this.update(cx, |app, cx| {
                app.discover_busy = None;
                match result {
                    Ok((source_id, entries, dead_pruned)) => {
                        let count = entries.len();
                        app.agent_search_results = entries;
                        app.status_message = Some(if source_id == "cache" {
                            if dead_pruned > 0 {
                                format!(
                                    "Found {count} live feeds from local directory cache (0 AI tokens · {dead_pruned} dead links pruned)"
                                )
                            } else {
                                format!(
                                    "Found {count} live feeds from local directory cache (0 AI tokens used)"
                                )
                            }
                        } else {
                            format!(
                                "Found {count} live feeds with {source_id} and cached them in your catalog"
                            )
                        });
                        app.reload_catalog(cx);
                    }
                    Err(err) => {
                        app.error_message = Some(err.to_string());
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    pub fn fill_category_with_agent(&mut self, category: String, cx: &mut Context<Self>) {
        if self.discover_busy.is_some() {
            return;
        }
        let settings = self.settings.clone();
        let storage = self.storage.clone();
        let agent_label = self.active_agent_label();
        let per_cat = settings.catalog_feeds_per_category.clamp(3, 12);

        self.discover_busy = Some(format!(
            "Curating {per_cat} feeds for \"{category}\" with {agent_label}…"
        ));
        self.error_message = None;
        cx.notify();

        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let existing: HashSet<String> = storage
                        .lock()
                        .ok()
                        .and_then(|db| db.list_catalog(None, "").ok())
                        .unwrap_or_default()
                        .into_iter()
                        .map(|e| e.url.trim_end_matches('/').to_lowercase())
                        .collect();

                    let (agent_id, entries) =
                        populate_category_with_agent(&settings, &category, &existing, per_cat)?;
                    let inserted = if let Ok(db) = storage.lock() {
                        db.upsert_catalog_entries(&entries).unwrap_or(0)
                    } else {
                        0
                    };
                    Ok::<(String, usize, usize), anyhow::Error>((agent_id, entries.len(), inserted))
                })
                .await;

            let _ = this.update(cx, |app, cx| {
                app.discover_busy = None;
                match result {
                    Ok((agent_id, found, inserted)) => {
                        app.status_message = Some(format!(
                            "Agent {agent_id} curated {found} feeds ({inserted} new added to catalog)"
                        ));
                        app.reload_catalog(cx);
                    }
                    Err(err) => {
                        app.error_message = Some(err.to_string());
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    pub fn fill_entire_catalog_with_agent(&mut self, cx: &mut Context<Self>) {
        if self.discover_busy.is_some() {
            return;
        }
        let settings = self.settings.clone();
        let storage = self.storage.clone();
        let agent_label = self.active_agent_label();
        let categories: Vec<String> = all_catalog_categories()
            .into_iter()
            .map(String::from)
            .collect();
        let per_cat = settings.catalog_feeds_per_category.clamp(3, 8);

        self.discover_busy = Some(format!(
            "Populating {} categories with {}…",
            categories.len(),
            agent_label
        ));
        self.error_message = None;
        cx.notify();

        cx.spawn(async move |this, cx| {
            let mut total_added = 0usize;
            let total_cats = categories.len();

            for (completed, category) in categories.into_iter().enumerate() {
                let _ = this.update(cx, |app, cx| {
                    app.discover_busy = Some(format!(
                        "Populating catalog ({}/{total_cats}): {category}…",
                        completed + 1
                    ));
                    cx.notify();
                });

                let s_clone = settings.clone();
                let st_clone = storage.clone();
                let cat_clone = category.clone();

                let step_res = cx
                    .background_executor()
                    .spawn(async move {
                        let existing: HashSet<String> = st_clone
                            .lock()
                            .ok()
                            .and_then(|db| db.list_catalog(None, "").ok())
                            .unwrap_or_default()
                            .into_iter()
                            .map(|e| e.url.trim_end_matches('/').to_lowercase())
                            .collect();
                        let (_agent, entries) =
                            populate_category_with_agent(&s_clone, &cat_clone, &existing, per_cat)?;
                        let inserted = if let Ok(db) = st_clone.lock() {
                            db.upsert_catalog_entries(&entries).unwrap_or(0)
                        } else {
                            0
                        };
                        Ok::<usize, anyhow::Error>(inserted)
                    })
                    .await;

                match step_res {
                    Ok(added) => {
                        total_added += added;
                        let _ = this.update(cx, |app, cx| app.reload_catalog(cx));
                    }
                    Err(err) => {
                        let _ = this.update(cx, |app, cx| {
                            app.discover_busy = None;
                            app.error_message = Some(format!("Stopped at {category}: {err}"));
                            cx.notify();
                        });
                        return;
                    }
                }
            }

            let _ = this.update(cx, |app, cx| {
                app.discover_busy = None;
                app.status_message = Some(format!(
                    "Populated {total_cats} catalog categories · {total_added} new feeds added"
                ));
                app.reload_catalog(cx);
            });
        })
        .detach();
    }

    pub fn sync_subscriptions_to_catalog(&mut self, cx: &mut Context<Self>) {
        let added = self
            .storage
            .lock()
            .ok()
            .and_then(|db| db.sync_subscriptions_into_catalog().ok())
            .unwrap_or(0);
        self.reload_catalog(cx);
        self.status_message = Some(if added > 0 {
            format!("Synced your subscriptions into the catalog (+{added} new)")
        } else {
            "All of your current subscriptions are already in the catalog".into()
        });
        cx.notify();
    }

    pub fn subscribe_starter_pack(&mut self, pack_id: String, cx: &mut Context<Self>) {
        let Some(pack) = crate::catalog::starter_packs()
            .into_iter()
            .find(|p| p.id == pack_id)
        else {
            return;
        };
        let pack_title = pack.title.to_string();
        let no_shorts = self.youtube_no_shorts;
        let all_curated = crate::catalog::curated_catalog();
        let mut entries: Vec<CatalogEntry> = Vec::new();
        for url in pack.feed_urls {
            let norm = url.trim_end_matches('/').to_lowercase();
            let alt_norm = crate::catalog::youtube_shorts_free_url(url)
                .map(|u| u.trim_end_matches('/').to_lowercase());
            if self.subscribed_urls.contains(&norm)
                || alt_norm
                    .as_ref()
                    .is_some_and(|a| self.subscribed_urls.contains(a))
            {
                continue;
            }
            if let Some(mut entry) = all_curated
                .iter()
                .find(|e| e.url.trim_end_matches('/').eq_ignore_ascii_case(url.trim_end_matches('/')))
                .cloned()
            {
                if no_shorts
                    && let Some(clean) = crate::catalog::youtube_shorts_free_url(&entry.url)
                {
                    entry.url = clean;
                }
                entries.push(entry);
            }
        }

        if entries.is_empty() {
            self.status_message = Some(format!("Already following every source in \"{pack_title}\""));
            cx.notify();
            return;
        }

        let total = entries.len();
        self.status_message = Some(format!("Following \"{pack_title}\" ({total} sources)…"));
        cx.notify();

        let storage = self.storage.clone();
        cx.spawn(async move |this, cx| {
            let summary = cx
                .background_executor()
                .spawn(async move {
                    let mut subscribed = 0usize;
                    let mut new_articles = 0usize;
                    for entry in entries {
                        let fetched = discover_and_fetch_feed(&entry.url);
                        if let Ok(db) = storage.lock() {
                            match fetched {
                                Ok(f) => {
                                    if let Ok(id) = db.add_feed(
                                        if entry.title.is_empty() {
                                            &f.title
                                        } else {
                                            &entry.title
                                        },
                                        &f.url,
                                        if f.site_url.is_empty() {
                                            &entry.site_url
                                        } else {
                                            &f.site_url
                                        },
                                        &entry.category,
                                        if f.description.is_empty() {
                                            &entry.description
                                        } else {
                                            &f.description
                                        },
                                        f.icon_url.as_deref(),
                                    ) {
                                        subscribed += 1;
                                        let _ = db.record_feed_fetch_success(
                                            id,
                                            Some(&f.title),
                                            Some(&f.site_url),
                                            Some(&f.description),
                                            f.icon_url.as_deref(),
                                        );
                                        if let Ok(n) = db.upsert_articles(id, &f.articles) {
                                            new_articles += n;
                                        }
                                    }
                                }
                                Err(err) => {
                                    if let Ok(id) = db.add_feed(
                                        &entry.title,
                                        &entry.url,
                                        &entry.site_url,
                                        &entry.category,
                                        &entry.description,
                                        None,
                                    ) {
                                        subscribed += 1;
                                        let _ = db.record_feed_fetch_error(id, &err.to_string());
                                    }
                                }
                            }
                        }
                    }
                    (subscribed, new_articles)
                })
                .await;

            let _ = this.update(cx, |app, cx| {
                app.status_message = Some(format!(
                    "Followed \"{pack_title}\": {}/{} sources added · {} articles fetched",
                    summary.0, total, summary.1
                ));
                app.reload_all_from_db(cx);
            });
        })
        .detach();
    }

    pub fn subscribe_category_bundle(
        &mut self,
        category: String,
        candidates: Vec<CatalogEntry>,
        cx: &mut Context<Self>,
    ) {
        let no_shorts = self.youtube_no_shorts;
        let entries: Vec<CatalogEntry> = candidates
            .into_iter()
            .filter(|e| {
                let norm = e.url.trim_end_matches('/').to_lowercase();
                let alt = crate::catalog::youtube_shorts_free_url(&e.url)
                    .map(|u| u.trim_end_matches('/').to_lowercase());
                !self.subscribed_urls.contains(&norm)
                    && !alt
                        .as_ref()
                        .is_some_and(|a| self.subscribed_urls.contains(a))
            })
            .map(|mut e| {
                if no_shorts
                    && let Some(clean) = crate::catalog::youtube_shorts_free_url(&e.url)
                {
                    e.url = clean;
                }
                e
            })
            .collect();

        if entries.is_empty() {
            self.status_message = Some(format!("Already subscribed to every feed in \"{category}\""));
            cx.notify();
            return;
        }

        let total = entries.len();
        self.status_message = Some(format!("Subscribing to {total} feeds in \"{category}\"…"));
        cx.notify();

        let storage = self.storage.clone();
        cx.spawn(async move |this, cx| {
            let summary = cx
                .background_executor()
                .spawn(async move {
                    let mut subscribed = 0usize;
                    let mut new_articles = 0usize;
                    for entry in entries {
                        let fetched = discover_and_fetch_feed(&entry.url);
                        if let Ok(db) = storage.lock() {
                            match fetched {
                                Ok(f) => {
                                    if let Ok(id) = db.add_feed(
                                        if entry.title.is_empty() {
                                            &f.title
                                        } else {
                                            &entry.title
                                        },
                                        &f.url,
                                        if f.site_url.is_empty() {
                                            &entry.site_url
                                        } else {
                                            &f.site_url
                                        },
                                        &entry.category,
                                        if f.description.is_empty() {
                                            &entry.description
                                        } else {
                                            &f.description
                                        },
                                        f.icon_url.as_deref(),
                                    ) {
                                        subscribed += 1;
                                        if let Ok(n) = db.upsert_articles(id, &f.articles) {
                                            new_articles += n;
                                        }
                                        let _ = db.record_feed_fetch_success(id, None, None, None, None);
                                    }
                                }
                                Err(err) => {
                                    if let Ok(id) = db.add_feed(
                                        &entry.title,
                                        &entry.url,
                                        &entry.site_url,
                                        &entry.category,
                                        &entry.description,
                                        None,
                                    ) {
                                        subscribed += 1;
                                        let _ = db.record_feed_fetch_error(id, &err.to_string());
                                    }
                                }
                            }
                        }
                    }
                    (subscribed, new_articles)
                })
                .await;

            let _ = this.update(cx, |app, cx| {
                let (subscribed, new_articles) = summary;
                app.status_message = Some(format!(
                    "Followed \"{category}\" bundle · {subscribed} feeds added · {new_articles} articles"
                ));
                app.reload_all_from_db(cx);
            });
        })
        .detach();
    }

    pub fn export_opml_to_downloads(&mut self, cx: &mut Context<Self>) {
        let dir = dirs::download_dir().unwrap_or_else(|| dirs::home_dir().unwrap_or_default());
        let path = dir.join("omafeeds-subscriptions.opml");
        let xml = match self.storage.lock() {
            Ok(db) => db.export_opml(),
            Err(_) => Err(anyhow::anyhow!("database lock error")),
        };
        match xml {
            Ok(content) => {
                let tmp = path.with_extension("opml.tmp");
                match std::fs::write(&tmp, content).and_then(|_| std::fs::rename(&tmp, &path)) {
                    Ok(()) => {
                        self.status_message = Some(format!("Exported OPML to {}", path.display()));
                        self.error_message = None;
                    }
                    Err(err) => {
                        self.error_message = Some(format!("Failed writing OPML: {err}"));
                    }
                }
            }
            Err(err) => {
                self.error_message = Some(format!("OPML export failed: {err}"));
            }
        }
        cx.notify();
    }

    pub fn import_opml_from_path(&mut self, raw_path: &str, cx: &mut Context<Self>) {
        if raw_path.is_empty() {
            self.error_message = Some("Enter a path to an .opml file".into());
            cx.notify();
            return;
        }
        let expanded = if let Some(rest) = raw_path.strip_prefix("~/") {
            dirs::home_dir().unwrap_or_default().join(rest)
        } else {
            PathBuf::from(raw_path)
        };
        match std::fs::read_to_string(&expanded) {
            Ok(xml) => {
                let res = self
                    .storage
                    .lock()
                    .map_err(|_| anyhow::anyhow!("db lock"))
                    .and_then(|db| db.import_opml(&xml));
                match res {
                    Ok(count) => {
                        self.status_message =
                            Some(format!("Imported {count} feeds from {}", expanded.display()));
                        self.error_message = None;
                        self.reload_all_from_db(cx);
                        self.refresh_all_feeds(cx);
                    }
                    Err(err) => {
                        self.error_message = Some(format!("OPML parse failed: {err}"));
                        cx.notify();
                    }
                }
            }
            Err(err) => {
                self.error_message = Some(format!("Cannot read {}: {err}", expanded.display()));
                cx.notify();
            }
        }
    }

    pub fn open_add_feed_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.context_menu = None;
        self.active_modal = Some(ActiveModal::AddFeed);
        self.add_feed_url_input.update(cx, |i, cx| i.clear(window, cx));
        self.add_feed_category_input
            .update(cx, |i, cx| i.clear(window, cx));
        let h = self.add_feed_url_input.read(cx).focus_handle(cx);
        h.focus(window, cx);
        cx.notify();
    }

    pub fn open_settings_modal(
        &mut self,
        tab: Option<SettingsTab>,
        cx: &mut Context<Self>,
    ) {
        self.context_menu = None;
        if let Some(tab) = tab {
            self.settings_tab = tab;
        }
        self.settings_scroll.set_offset(point(px(0.0), px(0.0)));
        self.agents = discover_agents();
        self.reload_feed_health(cx);
        self.refresh_bar_plugin_status(cx);
        self.active_modal = Some(ActiveModal::Settings);
        cx.notify();
    }

    // --- Keyboard Action Handlers ---

    fn has_blocking_overlay(&self) -> bool {
        self.active_modal.is_some() || self.triage.is_some() || self.context_menu.is_some()
    }

    fn is_library_nav(&self) -> bool {
        !matches!(
            self.nav,
            NavTarget::AiBriefing
                | NavTarget::Storylines
                | NavTarget::Discover
                | NavTarget::Research
        )
    }

    fn on_next_article(&mut self, _: &NextArticle, _: &mut Window, cx: &mut Context<Self>) {
        if self.has_blocking_overlay() || self.quick_peek_article_id.is_some() || !self.is_library_nav() || self.articles.is_empty() {
            return;
        }
        let next_idx = match self.selected_article_id {
            None => 0,
            Some(id) => self
                .articles
                .iter()
                .position(|a| a.id == id)
                .map(|i| (i + 1).min(self.articles.len() - 1))
                .unwrap_or(0),
        };
        let next_id = self.articles[next_idx].id;
        self.list_scroll.scroll_to_item(next_idx);
        self.select_article(next_id, cx);
    }

    fn on_prev_article(&mut self, _: &PrevArticle, _: &mut Window, cx: &mut Context<Self>) {
        if self.has_blocking_overlay() || self.quick_peek_article_id.is_some() || !self.is_library_nav() || self.articles.is_empty() {
            return;
        }
        let prev_idx = match self.selected_article_id {
            None => 0,
            Some(id) => self
                .articles
                .iter()
                .position(|a| a.id == id)
                .map(|i| i.saturating_sub(1))
                .unwrap_or(0),
        };
        let prev_id = self.articles[prev_idx].id;
        self.list_scroll.scroll_to_item(prev_idx);
        self.select_article(prev_id, cx);
    }

    fn on_toggle_read(&mut self, _: &ToggleRead, _: &mut Window, cx: &mut Context<Self>) {
        if self.has_blocking_overlay() {
            return;
        }
        if let Some(id) = self.quick_peek_article_id {
            self.toggle_read_for(id, cx);
            return;
        }
        if !self.is_library_nav() {
            return;
        }
        if let Some(id) = self.selected_article_id {
            self.toggle_read_for(id, cx);
        }
    }

    fn on_toggle_star(&mut self, _: &ToggleStar, _: &mut Window, cx: &mut Context<Self>) {
        if self.active_modal.is_some() || self.context_menu.is_some() {
            return;
        }
        if self.triage.is_some() {
            self.triage_decide(TriageDecision::Starred, cx);
            return;
        }
        if let Some(id) = self.quick_peek_article_id {
            self.toggle_star_for(id, cx);
            return;
        }
        if !self.is_library_nav() {
            return;
        }
        if let Some(id) = self.selected_article_id {
            self.toggle_star_for(id, cx);
        }
    }

    fn on_toggle_read_later(
        &mut self,
        _: &ToggleReadLater,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.active_modal.is_some() || self.context_menu.is_some() {
            return;
        }
        if self.triage.is_some() {
            self.triage_decide(TriageDecision::SavedLater, cx);
            return;
        }
        if let Some(id) = self.quick_peek_article_id {
            self.toggle_read_later_for(id, cx);
            return;
        }
        if !self.is_library_nav() {
            return;
        }
        if let Some(id) = self.selected_article_id {
            self.toggle_read_later_for(id, cx);
        }
    }

    fn on_open_external(&mut self, _: &OpenExternal, _: &mut Window, cx: &mut Context<Self>) {
        if self.active_modal.is_some() || self.context_menu.is_some() {
            return;
        }
        if let Some(id) = self.triage.as_ref().and_then(|s| s.current_article_id()) {
            if let Some(url) = self.find_article_anywhere(id).map(|a| a.url) {
                self.open_article_in_browser(&url, cx);
            }
            return;
        }
        if let Some(id) = self.quick_peek_article_id {
            if let Some(url) = self.find_article_anywhere(id).map(|a| a.url) {
                self.open_article_in_browser(&url, cx);
            }
            return;
        }
        if let Some(url) = self.selected_article().map(|a| a.url.clone()) {
            self.open_article_in_browser(&url, cx);
        }
    }

    fn on_fetch_full_article(
        &mut self,
        _: &FetchFullArticle,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.has_blocking_overlay() {
            return;
        }
        if let Some(id) = self.quick_peek_article_id {
            self.fetch_full_article_for(id, false, cx);
            return;
        }
        if !self.is_library_nav() {
            return;
        }
        if let Some(id) = self.selected_article_id {
            self.fetch_full_article_for(id, false, cx);
        }
    }

    fn on_play_video(&mut self, _: &PlayVideo, _: &mut Window, cx: &mut Context<Self>) {
        if self.has_blocking_overlay() {
            return;
        }
        let target_article = self
            .quick_peek_article_id
            .and_then(|id| self.find_article_anywhere(id))
            .or_else(|| self.selected_article().cloned());
        let Some(article) = target_article else {
            return;
        };
        let blocks = parse_content_blocks(
            article.effective_content_html(),
            article.effective_content_text(),
            Some(&article.url),
        );
        let first_video = blocks.into_iter().find_map(|b| match b {
            ContentBlock::Video {
                url,
                title,
                provider,
                ..
            } => Some((url, title, provider)),
            _ => None,
        });
        if let Some((url, title, provider)) = first_video {
            if self.playing_video_url.as_deref() == Some(url.as_str()) {
                self.stop_video_pip(cx);
            } else {
                self.play_video_pip(url, title.or(Some(article.title)), provider, cx);
            }
        } else {
            self.status_message = Some("No video found in this article".into());
            cx.notify();
        }
    }

    fn on_refresh_all(&mut self, _: &RefreshAll, _: &mut Window, cx: &mut Context<Self>) {
        if self.has_blocking_overlay() {
            return;
        }
        self.refresh_all_feeds(cx);
    }

    fn on_mark_all_read(&mut self, _: &MarkAllRead, _: &mut Window, cx: &mut Context<Self>) {
        if self.has_blocking_overlay() || self.quick_peek_article_id.is_some() || !self.is_library_nav() {
            return;
        }
        self.mark_all_current_read(cx);
    }

    fn on_focus_search(&mut self, _: &FocusSearch, window: &mut Window, cx: &mut Context<Self>) {
        if self.has_blocking_overlay() {
            return;
        }
        self.quick_peek_article_id = None;
        if self.nav == NavTarget::Discover {
            let h = self.discover_input.read(cx).focus_handle(cx);
            h.focus(window, cx);
        } else {
            let h = self.search_input.read(cx).focus_handle(cx);
            h.focus(window, cx);
        }
    }

    fn on_open_add_feed(&mut self, _: &OpenAddFeed, window: &mut Window, cx: &mut Context<Self>) {
        if self.has_blocking_overlay() {
            return;
        }
        self.quick_peek_article_id = None;
        self.open_add_feed_modal(window, cx);
    }

    fn on_open_settings(&mut self, _: &OpenSettings, _: &mut Window, cx: &mut Context<Self>) {
        if self.active_modal == Some(ActiveModal::CommandPalette) {
            return;
        }
        self.triage = None;
        self.quick_peek_article_id = None;
        self.open_settings_modal(None, cx);
    }

    fn on_toggle_shortcuts(&mut self, _: &ToggleShortcuts, _: &mut Window, cx: &mut Context<Self>) {
        if self.active_modal.is_some() && self.active_modal != Some(ActiveModal::Shortcuts) {
            return;
        }
        self.active_modal = if self.active_modal == Some(ActiveModal::Shortcuts) {
            None
        } else {
            Some(ActiveModal::Shortcuts)
        };
        cx.notify();
    }

    fn on_toggle_focus_mode(
        &mut self,
        _: &ToggleFocusMode,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.has_blocking_overlay() {
            return;
        }
        self.toggle_focus_mode(cx);
    }

    fn on_close_overlay(&mut self, _: &CloseOverlay, window: &mut Window, cx: &mut Context<Self>) {
        if self.triage.is_some() {
            self.close_triage(cx);
        } else if self.context_menu.take().is_some()
            || self.pending_delete_feed_id.take().is_some()
            || self.quick_peek_article_id.take().is_some()
        {
            cx.notify();
        } else if self.active_modal.is_some() {
            self.active_modal = None;
            self.focus_handle.focus(window, cx);
            cx.notify();
        } else if self.focus_mode {
            self.focus_mode = false;
            cx.notify();
        } else if self.view_mode == PresentationMode::Cards && self.selected_article_id.is_some() {
            self.selected_article_id = None;
            cx.notify();
        } else if !self.search_query.is_empty() {
            self.search_query.clear();
            self.search_input.update(cx, |i, cx| i.clear(window, cx));
            self.reload_articles(cx);
        }
    }

    fn on_open_triage(&mut self, _: &OpenTriage, _: &mut Window, cx: &mut Context<Self>) {
        if self.active_modal.is_some() || self.context_menu.is_some() {
            return;
        }
        if self.triage.is_some() {
            self.close_triage(cx);
        } else {
            self.open_triage_deck(cx);
        }
    }

    fn on_quick_peek(&mut self, _: &QuickPeek, _: &mut Window, cx: &mut Context<Self>) {
        if self.active_modal.is_some() || self.context_menu.is_some() {
            return;
        }
        if self.triage.is_some() {
            self.triage_decide(TriageDecision::Skipped, cx);
            return;
        }
        if self.quick_peek_article_id.is_some() {
            self.quick_peek_article_id = None;
            cx.notify();
        } else if let Some(id) = self.selected_article_id {
            self.open_quick_peek(id, cx);
        }
    }

    fn on_triage_archive(&mut self, _: &TriageArchive, _: &mut Window, cx: &mut Context<Self>) {
        if self.active_modal.is_some() || self.context_menu.is_some() {
            return;
        }
        if self.triage.is_some() {
            self.triage_decide(TriageDecision::Archived, cx);
        }
    }

    fn on_triage_undo(&mut self, _: &TriageUndo, _: &mut Window, cx: &mut Context<Self>) {
        if self.active_modal.is_some() || self.context_menu.is_some() {
            return;
        }
        if self.triage.is_some() {
            self.triage_undo(cx);
        }
    }

    fn on_triage_open_full(&mut self, _: &TriageOpenFull, _: &mut Window, cx: &mut Context<Self>) {
        if self.active_modal.is_some() || self.context_menu.is_some() {
            return;
        }
        if let Some(session) = &self.triage {
            if let Some(id) = session.current_article_id() {
                self.triage = None;
                self.open_article_in_reader(id, cx);
            } else {
                // Dismiss completion card on Enter and sync the library list.
                self.close_triage(cx);
            }
            return;
        }
        if let Some(id) = self.quick_peek_article_id.take() {
            self.open_article_in_reader(id, cx);
        }
    }

    fn on_quit(&mut self, _: &QuitApp, _: &mut Window, cx: &mut Context<Self>) {
        self.stop_video_silent(cx);
        cx.quit();
    }
}

impl Drop for OmafeedsApp {
    fn drop(&mut self) {
        if let Ok(mut slot) = self.embedded_video.lock()
            && let Some(mut session) = slot.take()
        {
            session.stop();
        }
        if let Ok(mut player) = self.video_player.lock() {
            player.stop();
        }
    }
}

impl Focusable for OmafeedsApp {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for OmafeedsApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme.clone();

        let workspace = match self.nav {
            NavTarget::Discover => self.render_discover_view(window, cx).into_any_element(),
            NavTarget::AiBriefing => self.render_briefing_view(window, cx).into_any_element(),
            NavTarget::Storylines => self.render_storylines_view(window, cx).into_any_element(),
            NavTarget::Research => self.render_research_view(window, cx).into_any_element(),
            _ => self.render_reader_workspace(window, cx).into_any_element(),
        };

        let mut root = div()
            .id("omafeeds-root")
            .key_context("Reader")
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::on_next_article))
            .on_action(cx.listener(Self::on_prev_article))
            .on_action(cx.listener(Self::on_toggle_read))
            .on_action(cx.listener(Self::on_toggle_star))
            .on_action(cx.listener(Self::on_toggle_read_later))
            .on_action(cx.listener(Self::on_open_external))
            .on_action(cx.listener(Self::on_fetch_full_article))
            .on_action(cx.listener(Self::on_play_video))
            .on_action(cx.listener(Self::on_refresh_all))
            .on_action(cx.listener(Self::on_mark_all_read))
            .on_action(cx.listener(Self::on_focus_search))
            .on_action(cx.listener(Self::on_open_add_feed))
            .on_action(cx.listener(Self::on_open_settings))
            .on_action(cx.listener(Self::on_toggle_shortcuts))
            .on_action(cx.listener(Self::on_close_overlay))
            .on_action(cx.listener(Self::on_quit))
            .on_action(cx.listener(Self::on_toggle_command_palette))
            .on_action(cx.listener(|this, _: &ViewTitleList, _, cx| {
                if !this.has_blocking_overlay() {
                    this.set_view_mode(PresentationMode::TitleOnly, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &ViewMagazine, _, cx| {
                if !this.has_blocking_overlay() {
                    this.set_view_mode(PresentationMode::Magazine, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &ViewCards, _, cx| {
                if !this.has_blocking_overlay() {
                    this.set_view_mode(PresentationMode::Cards, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &ViewPost, _, cx| {
                if !this.has_blocking_overlay() {
                    this.set_view_mode(PresentationMode::Post, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &GoAllArticles, _, cx| {
                if !this.has_blocking_overlay() {
                    this.select_nav(NavTarget::AllArticles, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &GoUnread, _, cx| {
                if !this.has_blocking_overlay() {
                    this.select_nav(NavTarget::Unread, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &GoStarred, _, cx| {
                if !this.has_blocking_overlay() {
                    this.select_nav(NavTarget::Starred, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &GoDiscover, _, cx| {
                if !this.has_blocking_overlay() {
                    this.select_nav(NavTarget::Discover, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &GoBriefing, _, cx| {
                if !this.has_blocking_overlay() {
                    this.select_nav(NavTarget::AiBriefing, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &GoStorylines, _, cx| {
                if !this.has_blocking_overlay() {
                    this.select_nav(NavTarget::Storylines, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &GoResearch, _, cx| {
                if !this.has_blocking_overlay() {
                    this.select_nav(NavTarget::Research, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &NavigateBack, window, cx| {
                this.handle_mouse_back(window, cx);
            }))
            .on_action(cx.listener(|this, _: &NavigateForward, window, cx| {
                this.handle_mouse_forward(window, cx);
            }))
            .on_action(cx.listener(|this, _: &AiSummarizeCurrent, _, cx| {
                if this.active_modal.is_some() || this.context_menu.is_some() {
                    return;
                }
                if let Some(id) = this.triage.as_ref().and_then(|s| s.current_article_id()) {
                    this.run_ai_action_for(id, AiActionKind::Summarize, cx);
                } else if let Some(id) = this.quick_peek_article_id {
                    this.run_ai_action_for(id, AiActionKind::Summarize, cx);
                } else if this.is_library_nav() {
                    this.run_ai_on_selected(AiActionKind::Summarize, cx);
                }
            }))
            .on_action(cx.listener(Self::on_toggle_focus_mode))
            .on_action(cx.listener(Self::on_open_triage))
            .on_action(cx.listener(Self::on_quick_peek))
            .on_action(cx.listener(Self::on_triage_archive))
            .on_action(cx.listener(Self::on_triage_undo))
            .on_action(cx.listener(Self::on_triage_open_full))
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Back),
                cx.listener(|this, _, window, cx| {
                    this.handle_mouse_back(window, cx);
                }),
            )
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Forward),
                cx.listener(|this, _, window, cx| {
                    this.handle_mouse_forward(window, cx);
                }),
            )
            .relative()
            .flex()
            .flex_row()
            .size_full()
            .font_family(t.ui_font.clone())
            .bg(t.canvas_bg())
            .text_color(t.fg)
            .when(!self.focus_mode, |el| {
                el.child(self.render_sidebar(window, cx))
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(px(0.0))
                    .h_full()
                    .bg(t.canvas_bg())
                    .child(workspace)
                    .when(
                        self.status_message.is_some() || self.error_message.is_some(),
                        |el| el.child(self.render_status_bar(cx)),
                    ),
            );

        if let Some(peek) = self.render_quick_peek_overlay(cx) {
            root = root.child(peek);
        }

        if let Some(triage_el) = self.render_triage_overlay(cx) {
            root = root.child(triage_el);
        }

        if let Some(modal) = self.active_modal {
            root = root.child(self.render_modal_backdrop(modal, window, cx));
        }

        if let Some(pip) = self.render_pip_overlay(cx) {
            root = root.child(pip);
        }

        if let Some(menu) = self.context_menu.clone() {
            root = root.child(self.render_context_menu_overlay(&menu, window, cx));
        }

        root
    }
}

fn edition_keep_ids(edition: &DailyBriefEdition) -> Vec<i64> {
    let mut ids = Vec::new();
    let mut push = |story: &crate::models::BriefStory| {
        if story.article_id > 0 {
            ids.push(story.article_id);
        }
        for coverage in &story.also_covered_by {
            if coverage.article_id > 0 {
                ids.push(coverage.article_id);
            }
        }
    };
    if let Some(lead) = &edition.lead_story {
        push(lead);
    }
    for story in &edition.top_stories {
        push(story);
    }
    for section in &edition.sections {
        for story in &section.stories {
            push(story);
        }
    }
    for story in &edition.deep_reads {
        push(story);
    }
    ids.sort_unstable();
    ids.dedup();
    ids
}

/// One line for the footer. Drops clap usage dumps that follow an agent error.
fn brief_status(text: &str) -> String {
    let mut kept = String::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with("Usage:") || line.starts_with("For more information") {
            break;
        }
        if !kept.is_empty() {
            kept.push(' ');
        }
        kept.push_str(line);
    }
    if kept.chars().count() > 280 {
        let mut out: String = kept.chars().take(279).collect();
        out.push('…');
        return out;
    }
    kept
}

impl OmafeedsApp {
    fn render_status_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = &self.theme;
        let is_err = self.error_message.is_some();
        let text = brief_status(
            &self
                .error_message
                .clone()
                .or_else(|| self.status_message.clone())
                .unwrap_or_default(),
        );

        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .px_4()
            .py_1p5()
            .bg(if is_err {
                t.red.opacity(0.15)
            } else {
                t.bg_dark
            })
            .border_t_1()
            .border_color(if is_err {
                t.red.opacity(0.5)
            } else {
                t.border_subtle
            })
            .text_xs()
            .text_color(if is_err { t.red } else { t.fg_muted })
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .text_ellipsis()
                    .child(text),
            )
            .child(
                div()
                    .id("dismiss-status")
                    .cursor_pointer()
                    .px_1p5()
                    .rounded(t.small_radius())
                    .hover(|s| s.bg(t.surface_hover))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.status_message = None;
                        this.error_message = None;
                        cx.notify();
                    }))
                    .child("Dismiss"),
            )
    }
}
