use gpui::{Context, MouseButton, MouseDownEvent, Pixels, Point, Window, div, prelude::*, px};

use crate::models::{AiActionKind, Article, BriefStory, CatalogEntry, NavTarget};
use crate::ui::app::OmafeedsApp;

const MENU_WIDTH: f32 = 236.0;
const MENU_ITEM_HEIGHT: f32 = 30.0;
const MENU_SEP_HEIGHT: f32 = 9.0;
const MENU_VERTICAL_PADDING: f32 = 10.0;
const VIEWPORT_MARGIN: f32 = 8.0;

#[derive(Debug, Clone)]
pub struct ContextMenuState {
    pub position: Point<Pixels>,
    pub target: ContextMenuTarget,
}

#[derive(Debug, Clone)]
pub enum ContextMenuTarget {
    SidebarFeed {
        feed_id: i64,
        title: String,
        url: String,
        site_url: String,
    },
    SidebarCategory {
        category: String,
        collapsed: bool,
    },
    SidebarSmartView {
        target: NavTarget,
        label: String,
    },
    Article {
        article_id: i64,
        feed_id: i64,
        url: String,
        is_read: bool,
        is_starred: bool,
        is_read_later: bool,
        has_full_content: bool,
        viewing_full: bool,
        in_reader: bool,
    },
    BriefStory {
        story: BriefStory,
        is_read: bool,
        is_starred: bool,
        is_read_later: bool,
        has_full_content: bool,
    },
    CatalogFeed {
        entry: CatalogEntry,
        is_subscribed: bool,
    },
}

#[derive(Debug, Clone)]
pub enum ContextMenuAction {
    OpenNav(NavTarget),
    MarkNavRead(NavTarget),
    RefreshFeed(i64),
    RefreshAllFeeds,
    BriefCategory(String),
    ToggleCategoryCollapse(String),
    UnsubscribeFeed(i64),
    OpenArticleInReader(i64),
    OpenInBrowser(String),
    CopyLink(String),
    ToggleRead(i64),
    ToggleStar(i64),
    ToggleReadLater(i64),
    QuickPeekArticle(i64),
    SendToResearch(i64),
    FetchFullArticle { article_id: i64, force_refetch: bool },
    AiSummarizeArticle(i64),
    CompareStoryCoverage(Box<BriefStory>),
    SubscribeCatalog(Box<CatalogEntry>),
}

#[derive(Debug, Clone)]
pub enum ContextMenuEntry {
    Item {
        id: &'static str,
        icon: &'static str,
        label: String,
        shortcut: Option<&'static str>,
        danger: bool,
        action: ContextMenuAction,
    },
    Separator,
}

/// Build the ordered list of context menu items for a given target.
pub fn build_context_menu_entries(target: &ContextMenuTarget) -> Vec<ContextMenuEntry> {
    let mut items = Vec::new();
    match target {
        ContextMenuTarget::SidebarFeed {
            feed_id,
            url,
            site_url,
            ..
        } => {
            items.push(ContextMenuEntry::Item {
                id: "ctx-feed-open",
                icon: "◉",
                label: "Open Feed".into(),
                shortcut: None,
                danger: false,
                action: ContextMenuAction::OpenNav(NavTarget::Feed(*feed_id)),
            });
            items.push(ContextMenuEntry::Item {
                id: "ctx-feed-mark-read",
                icon: "✓",
                label: "Mark All Read".into(),
                shortcut: None,
                danger: false,
                action: ContextMenuAction::MarkNavRead(NavTarget::Feed(*feed_id)),
            });
            items.push(ContextMenuEntry::Item {
                id: "ctx-feed-refresh",
                icon: "↻",
                label: "Refresh Feed".into(),
                shortcut: None,
                danger: false,
                action: ContextMenuAction::RefreshFeed(*feed_id),
            });
            items.push(ContextMenuEntry::Separator);
            let browser_url = if !site_url.trim().is_empty() {
                site_url.clone()
            } else {
                url.clone()
            };
            if !browser_url.trim().is_empty() {
                items.push(ContextMenuEntry::Item {
                    id: "ctx-feed-open-browser",
                    icon: "↗",
                    label: "Open Website in Browser".into(),
                    shortcut: None,
                    danger: false,
                    action: ContextMenuAction::OpenInBrowser(browser_url),
                });
            }
            if !url.trim().is_empty() {
                items.push(ContextMenuEntry::Item {
                    id: "ctx-feed-copy-url",
                    icon: "⧉",
                    label: "Copy Feed URL".into(),
                    shortcut: None,
                    danger: false,
                    action: ContextMenuAction::CopyLink(url.clone()),
                });
            }
            items.push(ContextMenuEntry::Separator);
            items.push(ContextMenuEntry::Item {
                id: "ctx-feed-unsub",
                icon: "×",
                label: "Unsubscribe".into(),
                shortcut: None,
                danger: true,
                action: ContextMenuAction::UnsubscribeFeed(*feed_id),
            });
        }
        ContextMenuTarget::SidebarCategory {
            category,
            collapsed,
        } => {
            items.push(ContextMenuEntry::Item {
                id: "ctx-cat-open",
                icon: "▸",
                label: "Open Category".into(),
                shortcut: None,
                danger: false,
                action: ContextMenuAction::OpenNav(NavTarget::Category(category.clone())),
            });
            items.push(ContextMenuEntry::Item {
                id: "ctx-cat-mark-read",
                icon: "✓",
                label: "Mark All Read".into(),
                shortcut: None,
                danger: false,
                action: ContextMenuAction::MarkNavRead(NavTarget::Category(category.clone())),
            });
            items.push(ContextMenuEntry::Item {
                id: "ctx-cat-brief",
                icon: "✦",
                label: "Brief Category".into(),
                shortcut: None,
                danger: false,
                action: ContextMenuAction::BriefCategory(category.clone()),
            });
            items.push(ContextMenuEntry::Separator);
            items.push(ContextMenuEntry::Item {
                id: "ctx-cat-toggle",
                icon: if *collapsed { "▾" } else { "▸" },
                label: if *collapsed {
                    "Expand Folder".into()
                } else {
                    "Collapse Folder".into()
                },
                shortcut: None,
                danger: false,
                action: ContextMenuAction::ToggleCategoryCollapse(category.clone()),
            });
        }
        ContextMenuTarget::SidebarSmartView { target, label } => {
            items.push(ContextMenuEntry::Item {
                id: "ctx-smart-open",
                icon: "◎",
                label: format!("Open {label}"),
                shortcut: None,
                danger: false,
                action: ContextMenuAction::OpenNav(target.clone()),
            });
            if matches!(
                target,
                NavTarget::AllArticles | NavTarget::Unread | NavTarget::Starred | NavTarget::ReadLater
            ) {
                items.push(ContextMenuEntry::Item {
                    id: "ctx-smart-mark-read",
                    icon: "✓",
                    label: "Mark All Read".into(),
                    shortcut: None,
                    danger: false,
                    action: ContextMenuAction::MarkNavRead(target.clone()),
                });
            }
            items.push(ContextMenuEntry::Separator);
            items.push(ContextMenuEntry::Item {
                id: "ctx-smart-refresh",
                icon: "↻",
                label: "Refresh All Feeds".into(),
                shortcut: Some("R"),
                danger: false,
                action: ContextMenuAction::RefreshAllFeeds,
            });
        }
        ContextMenuTarget::Article {
            article_id,
            feed_id,
            url,
            is_read,
            is_starred,
            is_read_later,
            has_full_content,
            viewing_full,
            in_reader,
        } => {
            if !*in_reader {
                items.push(ContextMenuEntry::Item {
                    id: "ctx-art-open-reader",
                    icon: "◉",
                    label: "Open in Reader".into(),
                    shortcut: None,
                    danger: false,
                    action: ContextMenuAction::OpenArticleInReader(*article_id),
                });
                items.push(ContextMenuEntry::Item {
                    id: "ctx-art-quick-peek",
                    icon: "◧",
                    label: "Quick Peek".into(),
                    shortcut: Some("Space"),
                    danger: false,
                    action: ContextMenuAction::QuickPeekArticle(*article_id),
                });
            }
            items.push(ContextMenuEntry::Item {
                id: "ctx-art-research",
                icon: "✶",
                label: "Investigate / Research".into(),
                shortcut: None,
                danger: false,
                action: ContextMenuAction::SendToResearch(*article_id),
            });
            if !url.trim().is_empty() {
                items.push(ContextMenuEntry::Item {
                    id: "ctx-art-open-browser",
                    icon: "↗",
                    label: "Open in Browser".into(),
                    shortcut: Some("V"),
                    danger: false,
                    action: ContextMenuAction::OpenInBrowser(url.clone()),
                });
                items.push(ContextMenuEntry::Item {
                    id: "ctx-art-copy-link",
                    icon: "⧉",
                    label: "Copy Link".into(),
                    shortcut: None,
                    danger: false,
                    action: ContextMenuAction::CopyLink(url.clone()),
                });
            }
            items.push(ContextMenuEntry::Separator);
            items.push(ContextMenuEntry::Item {
                id: "ctx-art-toggle-read",
                icon: if *is_read { "○" } else { "●" },
                label: if *is_read {
                    "Mark as Unread".into()
                } else {
                    "Mark as Read".into()
                },
                shortcut: Some("M"),
                danger: false,
                action: ContextMenuAction::ToggleRead(*article_id),
            });
            items.push(ContextMenuEntry::Item {
                id: "ctx-art-toggle-star",
                icon: if *is_starred { "★" } else { "☆" },
                label: if *is_starred {
                    "Remove Star".into()
                } else {
                    "Star Article".into()
                },
                shortcut: Some("S"),
                danger: false,
                action: ContextMenuAction::ToggleStar(*article_id),
            });
            items.push(ContextMenuEntry::Item {
                id: "ctx-art-toggle-later",
                icon: "⚑",
                label: if *is_read_later {
                    "Remove from Read Later".into()
                } else {
                    "Save to Read Later".into()
                },
                shortcut: Some("L"),
                danger: false,
                action: ContextMenuAction::ToggleReadLater(*article_id),
            });
            items.push(ContextMenuEntry::Separator);
            items.push(ContextMenuEntry::Item {
                id: "ctx-art-fetch-full",
                icon: "▤",
                label: if *has_full_content {
                    if *viewing_full {
                        "Show RSS Excerpt".into()
                    } else {
                        "Show Full Article".into()
                    }
                } else {
                    "Fetch Full Article".into()
                },
                shortcut: Some("F"),
                danger: false,
                action: ContextMenuAction::FetchFullArticle {
                    article_id: *article_id,
                    force_refetch: false,
                },
            });
            items.push(ContextMenuEntry::Item {
                id: "ctx-art-ai-summarize",
                icon: "✦",
                label: "AI Summarize".into(),
                shortcut: Some("I"),
                danger: false,
                action: ContextMenuAction::AiSummarizeArticle(*article_id),
            });
            if *feed_id > 0 {
                items.push(ContextMenuEntry::Item {
                    id: "ctx-art-go-feed",
                    icon: "→",
                    label: "Go to Feed".into(),
                    shortcut: None,
                    danger: false,
                    action: ContextMenuAction::OpenNav(NavTarget::Feed(*feed_id)),
                });
            }
        }
        ContextMenuTarget::BriefStory {
            story,
            is_read,
            is_starred,
            is_read_later,
            has_full_content,
        } => {
            items.push(ContextMenuEntry::Item {
                id: "ctx-brief-open-reader",
                icon: "◉",
                label: "Open in Reader".into(),
                shortcut: None,
                danger: false,
                action: ContextMenuAction::OpenArticleInReader(story.article_id),
            });
            if !story.url.trim().is_empty() {
                items.push(ContextMenuEntry::Item {
                    id: "ctx-brief-open-browser",
                    icon: "↗",
                    label: "Open in Browser".into(),
                    shortcut: None,
                    danger: false,
                    action: ContextMenuAction::OpenInBrowser(story.url.clone()),
                });
                items.push(ContextMenuEntry::Item {
                    id: "ctx-brief-copy-link",
                    icon: "⧉",
                    label: "Copy Link".into(),
                    shortcut: None,
                    danger: false,
                    action: ContextMenuAction::CopyLink(story.url.clone()),
                });
            }
            if !story.also_covered_by.is_empty() {
                items.push(ContextMenuEntry::Item {
                    id: "ctx-brief-compare",
                    icon: "✦",
                    label: format!("Compare {} Sources", story.source_count()),
                    shortcut: None,
                    danger: false,
                    action: ContextMenuAction::CompareStoryCoverage(Box::new(story.clone())),
                });
            }
            items.push(ContextMenuEntry::Separator);
            items.push(ContextMenuEntry::Item {
                id: "ctx-brief-toggle-read",
                icon: if *is_read { "○" } else { "●" },
                label: if *is_read {
                    "Mark as Unread".into()
                } else {
                    "Mark as Read".into()
                },
                shortcut: None,
                danger: false,
                action: ContextMenuAction::ToggleRead(story.article_id),
            });
            items.push(ContextMenuEntry::Item {
                id: "ctx-brief-toggle-star",
                icon: if *is_starred { "★" } else { "☆" },
                label: if *is_starred {
                    "Remove Star".into()
                } else {
                    "Star Article".into()
                },
                shortcut: None,
                danger: false,
                action: ContextMenuAction::ToggleStar(story.article_id),
            });
            items.push(ContextMenuEntry::Item {
                id: "ctx-brief-toggle-later",
                icon: "⚑",
                label: if *is_read_later {
                    "Remove from Read Later".into()
                } else {
                    "Save to Read Later".into()
                },
                shortcut: None,
                danger: false,
                action: ContextMenuAction::ToggleReadLater(story.article_id),
            });
            items.push(ContextMenuEntry::Separator);
            items.push(ContextMenuEntry::Item {
                id: "ctx-brief-fetch-full",
                icon: "▤",
                label: if *has_full_content {
                    "Re-fetch Full Article".into()
                } else {
                    "Fetch Full Article".into()
                },
                shortcut: None,
                danger: false,
                action: ContextMenuAction::FetchFullArticle {
                    article_id: story.article_id,
                    force_refetch: *has_full_content,
                },
            });
        }
        ContextMenuTarget::CatalogFeed {
            entry,
            is_subscribed,
        } => {
            if !*is_subscribed {
                items.push(ContextMenuEntry::Item {
                    id: "ctx-catfeed-sub",
                    icon: "+",
                    label: "Follow Feed".into(),
                    shortcut: None,
                    danger: false,
                    action: ContextMenuAction::SubscribeCatalog(Box::new(entry.clone())),
                });
            }
            let browser_url = if !entry.site_url.trim().is_empty() {
                entry.site_url.clone()
            } else {
                entry.url.clone()
            };
            if !browser_url.trim().is_empty() {
                items.push(ContextMenuEntry::Item {
                    id: "ctx-catfeed-open-browser",
                    icon: "↗",
                    label: "Open Website in Browser".into(),
                    shortcut: None,
                    danger: false,
                    action: ContextMenuAction::OpenInBrowser(browser_url),
                });
            }
            if !entry.url.trim().is_empty() {
                items.push(ContextMenuEntry::Item {
                    id: "ctx-catfeed-copy-url",
                    icon: "⧉",
                    label: "Copy Feed URL".into(),
                    shortcut: None,
                    danger: false,
                    action: ContextMenuAction::CopyLink(entry.url.clone()),
                });
            }
        }
    }
    items
}

/// Estimate the vertical height of a rendered context menu for viewport clamping.
pub fn estimate_menu_height(entries: &[ContextMenuEntry]) -> f32 {
    let mut height = MENU_VERTICAL_PADDING;
    for entry in entries {
        match entry {
            ContextMenuEntry::Item { .. } => height += MENU_ITEM_HEIGHT,
            ContextMenuEntry::Separator => height += MENU_SEP_HEIGHT,
        }
    }
    height
}

/// Clamp a context menu's `(x, y)` origin so it stays completely inside the window viewport.
pub fn clamp_menu_position(
    anchor: (f32, f32),
    menu_size: (f32, f32),
    viewport: (f32, f32),
) -> (f32, f32) {
    let max_x = (viewport.0 - menu_size.0 - VIEWPORT_MARGIN).max(VIEWPORT_MARGIN);
    let max_y = (viewport.1 - menu_size.1 - VIEWPORT_MARGIN).max(VIEWPORT_MARGIN);
    let x = anchor.0.clamp(VIEWPORT_MARGIN, max_x);
    let y = anchor.1.clamp(VIEWPORT_MARGIN, max_y);
    (x, y)
}

impl OmafeedsApp {
    pub fn open_context_menu(
        &mut self,
        position: Point<Pixels>,
        target: ContextMenuTarget,
        cx: &mut Context<Self>,
    ) {
        self.pending_delete_feed_id = None;
        self.context_menu = Some(ContextMenuState { position, target });
        cx.notify();
    }

    pub fn close_context_menu(&mut self, cx: &mut Context<Self>) {
        if self.context_menu.take().is_some() {
            cx.notify();
        }
    }

    pub fn open_article_context_menu(
        &mut self,
        position: Point<Pixels>,
        article: &Article,
        in_reader: bool,
        cx: &mut Context<Self>,
    ) {
        let has_full = article.has_full_content();
        let viewing_full = has_full && !self.show_rss_fallback_ids.contains(&article.id);
        self.open_context_menu(
            position,
            ContextMenuTarget::Article {
                article_id: article.id,
                feed_id: article.feed_id,
                url: article.url.clone(),
                is_read: article.is_read,
                is_starred: article.is_starred,
                is_read_later: article.is_read_later,
                has_full_content: has_full,
                viewing_full,
                in_reader,
            },
            cx,
        );
    }

    pub fn open_brief_story_context_menu(
        &mut self,
        position: Point<Pixels>,
        story: BriefStory,
        cx: &mut Context<Self>,
    ) {
        let live = self.find_article_anywhere(story.article_id);
        let (is_read, is_starred, is_read_later, has_full_content) = live
            .map(|a| {
                (
                    a.is_read,
                    a.is_starred,
                    a.is_read_later,
                    a.has_full_content(),
                )
            })
            .unwrap_or((false, false, false, false));

        self.open_context_menu(
            position,
            ContextMenuTarget::BriefStory {
                story,
                is_read,
                is_starred,
                is_read_later,
                has_full_content,
            },
            cx,
        );
    }

    pub fn execute_context_menu_action(
        &mut self,
        action: ContextMenuAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.context_menu = None;
        match action {
            ContextMenuAction::OpenNav(target) => {
                self.select_nav(target, cx);
            }
            ContextMenuAction::MarkNavRead(target) => {
                self.mark_nav_read(&target, cx);
            }
            ContextMenuAction::RefreshFeed(feed_id) => {
                self.refresh_single_feed(feed_id, cx);
            }
            ContextMenuAction::RefreshAllFeeds => {
                self.refresh_all_feeds(cx);
            }
            ContextMenuAction::BriefCategory(category) => {
                self.brief_category(category, cx);
            }
            ContextMenuAction::ToggleCategoryCollapse(category) => {
                if !self.collapsed_categories.remove(&category) {
                    self.collapsed_categories.insert(category);
                }
                cx.notify();
            }
            ContextMenuAction::UnsubscribeFeed(feed_id) => {
                self.delete_feed(feed_id, cx);
            }
            ContextMenuAction::OpenArticleInReader(article_id) => {
                self.open_article_in_reader(article_id, cx);
            }
            ContextMenuAction::OpenInBrowser(url) => {
                self.open_article_in_browser(&url, cx);
            }
            ContextMenuAction::CopyLink(url) => {
                self.copy_link(&url, cx);
            }
            ContextMenuAction::ToggleRead(article_id) => {
                self.toggle_read_for(article_id, cx);
            }
            ContextMenuAction::ToggleStar(article_id) => {
                self.toggle_star_for(article_id, cx);
            }
            ContextMenuAction::ToggleReadLater(article_id) => {
                self.toggle_read_later_for(article_id, cx);
            }
            ContextMenuAction::QuickPeekArticle(article_id) => {
                self.open_quick_peek(article_id, cx);
            }
            ContextMenuAction::SendToResearch(article_id) => {
                self.send_article_to_research(article_id, cx);
            }
            ContextMenuAction::FetchFullArticle {
                article_id,
                force_refetch,
            } => {
                self.fetch_full_article_for(article_id, force_refetch, cx);
            }
            ContextMenuAction::AiSummarizeArticle(article_id) => {
                if let Some(article) = self.find_article_anywhere(article_id) {
                    self.run_ai_on_article(article, AiActionKind::Summarize, cx);
                }
            }
            ContextMenuAction::CompareStoryCoverage(story) => {
                self.compare_story_coverage(*story, false, cx);
            }
            ContextMenuAction::SubscribeCatalog(entry) => {
                self.subscribe_catalog_entry(*entry, cx);
            }
        }
        self.focus_handle.focus(window, cx);
    }

    pub fn render_context_menu_overlay(
        &self,
        menu: &ContextMenuState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = self.theme.clone();
        let entries = build_context_menu_entries(&menu.target);
        let est_height = estimate_menu_height(&entries);
        let viewport = window.viewport_size();
        let (x, y) = clamp_menu_position(
            (menu.position.x.into(), menu.position.y.into()),
            (MENU_WIDTH, est_height),
            (viewport.width.into(), viewport.height.into()),
        );

        let mut list = div()
            .id("context-menu-panel")
            .absolute()
            .left(px(x))
            .top(px(y))
            .w(px(MENU_WIDTH))
            .py_1()
            .px_1()
            .rounded(t.radius())
            .bg(t.modal_bg())
            .border_1()
            .border_color(t.glass_border())
            .shadow_lg()
            .flex()
            .flex_col()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation());

        for entry in entries {
            match entry {
                ContextMenuEntry::Separator => {
                    list = list.child(
                        div()
                            .my_1()
                            .mx_1()
                            .h(px(1.0))
                            .bg(t.border_subtle),
                    );
                }
                ContextMenuEntry::Item {
                    id,
                    icon,
                    label,
                    shortcut,
                    danger,
                    action,
                } => {
                    let t_i = t.clone();
                    list = list.child(
                        div()
                            .id(id)
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .px_2p5()
                            .py_1p5()
                            .rounded(t_i.small_radius())
                            .text_xs()
                            .text_color(if danger { t_i.red } else { t_i.fg_bright })
                            .hover(|s| {
                                if danger {
                                    s.bg(t_i.red.opacity(0.16)).text_color(t_i.red)
                                } else {
                                    s.bg(t_i.accent_soft).text_color(t_i.accent)
                                }
                            })
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                                    cx.stop_propagation();
                                    this.execute_context_menu_action(action.clone(), window, cx);
                                }),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .min_w(px(0.0))
                                    .child(
                                        div()
                                            .w(px(14.0))
                                            .text_color(if danger { t_i.red } else { t_i.fg_muted })
                                            .child(icon),
                                    )
                                    .child(div().truncate().child(label)),
                            )
                            .when_some(shortcut, |el, key| {
                                el.child(
                                    div()
                                        .text_xs()
                                        .font_family(t_i.mono_font.clone())
                                        .text_color(t_i.fg_subtle)
                                        .child(key),
                                )
                            }),
                    );
                }
            }
        }

        div()
            .id("context-menu-backdrop")
            .absolute()
            .inset_0()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.close_context_menu(cx);
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.close_context_menu(cx);
                }),
            )
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.close_context_menu(cx);
                }),
            )
            .child(list)
    }
}
