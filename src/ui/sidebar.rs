use std::collections::BTreeMap;

use gpui::{Context, Focusable, MouseButton, MouseDownEvent, Window, div, prelude::*, px};

use crate::agent::discover_agents;
use crate::models::{Feed, NavTarget};
use crate::ui::app::{ActiveModal, OmafeedsApp};
use crate::ui::context_menu::ContextMenuTarget;

impl OmafeedsApp {
    pub fn render_sidebar(&self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme.clone();
        let active_agent = self.active_agent_label();

        // Group feeds by category in deterministic order.
        let mut categories: BTreeMap<String, Vec<Feed>> = BTreeMap::new();
        for feed in &self.feeds {
            categories
                .entry(feed.category.clone())
                .or_default()
                .push(feed.clone());
        }

        let smart_nav_row = |id: &'static str,
                             icon: &'static str,
                             label: &'static str,
                             count: Option<usize>,
                             highlight_count: bool,
                             target: NavTarget,
                             cx: &mut Context<Self>| {
            let active = self.nav == target;
            let t = self.theme.clone();
            let target_for_ctx = target.clone();
            div()
                .id(id)
                .cursor_pointer()
                .flex()
                .items_center()
                .justify_between()
                .px_2p5()
                .py_1p5()
                .rounded(t.small_radius())
                .bg(if active {
                    t.accent_soft
                } else {
                    gpui::transparent_black()
                })
                .text_color(if active { t.fg_bright } else { t.fg })
                .hover(|s| s.bg(if active { t.accent_soft } else { t.surface_hover }))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.select_nav(target.clone(), cx);
                }))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        this.open_context_menu(
                            ev.position,
                            ContextMenuTarget::SidebarSmartView {
                                target: target_for_ctx.clone(),
                                label: label.to_string(),
                            },
                            cx,
                        );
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
                                .text_xs()
                                .w(px(16.0))
                                .text_color(if active { t.accent } else { t.fg_muted })
                                .child(icon),
                        )
                        .child(
                            div()
                                .text_sm()
                                .when(active, |d| d.font_weight(gpui::FontWeight::SEMIBOLD))
                                .truncate()
                                .child(label),
                        ),
                )
                .when_some(count.filter(|&c| c > 0), |el, c| {
                    el.child(
                        div()
                            .text_xs()
                            .px_1p5()
                            .py_0p5()
                            .rounded(t.small_radius())
                            .bg(if highlight_count && active {
                                t.accent
                            } else if highlight_count {
                                t.accent_soft
                            } else {
                                t.bg_elevated
                            })
                            .text_color(if highlight_count && active {
                                t.accent_fg
                            } else if highlight_count {
                                t.accent
                            } else {
                                t.fg_muted
                            })
                            .child(format!("{c}")),
                    )
                })
        };

        let mut feed_tree = div().flex().flex_col().gap_1();
        for (category, cat_feeds) in categories {
            let cat_unread: usize = cat_feeds.iter().map(|f| f.unread_count).sum();
            let collapsed = self.collapsed_categories.contains(&category);
            let cat_active = self.nav == NavTarget::Category(category.clone());
            let cat_for_toggle = category.clone();
            let cat_for_select = category.clone();
            let cat_for_brief = category.clone();
            let cat_for_ctx = category.clone();
            let t_cat = t.clone();

            let header = div()
                .id(gpui::SharedString::from(format!("cat-header-{category}")))
                .flex()
                .items_center()
                .justify_between()
                .px_1p5()
                .py_1()
                .rounded(t_cat.small_radius())
                .bg(if cat_active {
                    t_cat.accent_soft
                } else {
                    gpui::transparent_black()
                })
                .hover(|s| {
                    s.bg(if cat_active {
                        t_cat.accent_soft
                    } else {
                        t_cat.surface_hover
                    })
                })
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        this.open_context_menu(
                            ev.position,
                            ContextMenuTarget::SidebarCategory {
                                category: cat_for_ctx.clone(),
                                collapsed,
                            },
                            cx,
                        );
                    }),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .flex_1()
                        .min_w(px(0.0))
                        .child(
                            div()
                                .id(gpui::SharedString::from(format!("cat-toggle-{category}")))
                                .cursor_pointer()
                                .px_1()
                                .text_xs()
                                .text_color(t_cat.fg_muted)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if !this.collapsed_categories.remove(&cat_for_toggle) {
                                        this.collapsed_categories.insert(cat_for_toggle.clone());
                                    }
                                    cx.notify();
                                }))
                                .child(if collapsed { "▸" } else { "▾" }),
                        )
                        .child(
                            div()
                                .id(gpui::SharedString::from(format!("cat-select-{category}")))
                                .cursor_pointer()
                                .flex_1()
                                .min_w(px(0.0))
                                .text_xs()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(if cat_active {
                                    t_cat.accent
                                } else {
                                    t_cat.fg_muted
                                })
                                .truncate()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.select_nav(NavTarget::Category(cat_for_select.clone()), cx);
                                }))
                                .child(category.clone()),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .when(cat_unread > 0, |el| {
                            el.child(
                                div()
                                    .text_xs()
                                    .text_color(t_cat.fg_muted)
                                    .pr_0p5()
                                    .child(format!("{cat_unread}")),
                            )
                        })
                        .child(
                            div()
                                .id(gpui::SharedString::from(format!("cat-brief-{category}")))
                                .cursor_pointer()
                                .px_1()
                                .rounded(t_cat.small_radius())
                                .text_xs()
                                .text_color(t_cat.fg_subtle)
                                .hover(|s| {
                                    s.text_color(t_cat.magenta)
                                        .bg(t_cat.magenta.opacity(0.14))
                                })
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.brief_category(cat_for_brief.clone(), cx);
                                }))
                                .child("✦"),
                        ),
                );

            feed_tree = feed_tree.child(header);

            if !collapsed {
                for feed in cat_feeds {
                    let feed_id = feed.id;
                    let feed_active = self.nav == NavTarget::Feed(feed_id);
                    let has_err = feed.last_error.is_some();
                    let t_f = t.clone();
                    let feed_title_ctx = feed.title.clone();
                    let feed_url_ctx = feed.url.clone();
                    let feed_site_ctx = feed.site_url.clone();
                    let feed_mid_url = if !feed.site_url.trim().is_empty() {
                        feed.site_url.clone()
                    } else {
                        feed.url.clone()
                    };
                    let initial = feed
                        .title
                        .chars()
                        .next()
                        .unwrap_or('•')
                        .to_uppercase()
                        .to_string();

                    feed_tree = feed_tree.child(
                        div()
                            .id(("feed-row", feed_id as usize))
                            .group("feed-item")
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .justify_between()
                            .pl_5()
                            .pr_2()
                            .py_1()
                            .rounded(t_f.small_radius())
                            .bg(if feed_active {
                                t_f.accent_soft
                            } else {
                                gpui::transparent_black()
                            })
                            .hover(|s| {
                                s.bg(if feed_active {
                                    t_f.accent_soft
                                } else {
                                    t_f.surface_hover
                                })
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.select_nav(NavTarget::Feed(feed_id), cx);
                            }))
                            .on_mouse_down(
                                MouseButton::Right,
                                cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                                    cx.stop_propagation();
                                    this.open_context_menu(
                                        ev.position,
                                        ContextMenuTarget::SidebarFeed {
                                            feed_id,
                                            title: feed_title_ctx.clone(),
                                            url: feed_url_ctx.clone(),
                                            site_url: feed_site_ctx.clone(),
                                        },
                                        cx,
                                    );
                                }),
                            )
                            .on_mouse_down(
                                MouseButton::Middle,
                                cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.open_article_in_browser(&feed_mid_url, cx);
                                }),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .w(px(18.0))
                                            .h(px(18.0))
                                            .rounded(t_f.small_radius())
                                            .bg(if has_err {
                                                t_f.red.opacity(0.2)
                                            } else if feed_active {
                                                t_f.accent
                                            } else {
                                                t_f.bg_elevated
                                            })
                                            .text_color(if has_err {
                                                t_f.red
                                            } else if feed_active {
                                                t_f.accent_fg
                                            } else {
                                                t_f.fg_muted
                                            })
                                            .text_xs()
                                            .font_weight(gpui::FontWeight::BOLD)
                                            .child(if has_err { "!".to_string() } else { initial }),
                                    )
                                    .child(
                                        div()
                                            .text_sm()
                                            .text_color(if feed_active {
                                                t_f.fg_bright
                                            } else if feed.unread_count > 0 {
                                                t_f.fg
                                            } else {
                                                t_f.fg_muted
                                            })
                                            .when(feed.unread_count > 0, |d| d.font_weight(gpui::FontWeight::MEDIUM))
                                            .truncate()
                                            .child(feed.title.clone()),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .when(feed.unread_count > 0, |el| {
                                        el.child(
                                            div()
                                                .text_xs()
                                                .text_color(if feed_active {
                                                    t_f.accent
                                                } else {
                                                    t_f.fg_muted
                                                })
                                                .child(format!("{}", feed.unread_count)),
                                        )
                                    })
                                    .child(
                                        div()
                                            .id(("feed-del", feed_id as usize))
                                            .cursor_pointer()
                                            .px_1()
                                            .rounded(t_f.small_radius())
                                            .text_xs()
                                            .text_color(t_f.fg_subtle)
                                            .hover(|s| s.text_color(t_f.red).bg(t_f.red.opacity(0.14)))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.delete_feed(feed_id, cx);
                                            }))
                                            .child("×"),
                                    ),
                            ),
                    );
                }
            }
        }

        div()
            .flex()
            .flex_col()
            .w(px(260.0))
            .flex_shrink_0()
            .h_full()
            .bg(t.bg_dark)
            .border_r_1()
            .border_color(t.border_subtle)
            // Brand header
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px_3()
                    .py_3()
                    .border_b_1()
                    .border_color(t.border_subtle)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .w(px(26.0))
                                    .h(px(26.0))
                                    .rounded(t.small_radius())
                                    .bg(t.accent)
                                    .text_color(t.accent_fg)
                                    .text_sm()
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .child("◉"),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_weight(gpui::FontWeight::BOLD)
                                            .text_color(t.fg_bright)
                                            .child("Omafeeds"),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(t.fg_muted)
                                            .child(format!("✦ {active_agent}")),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(
                                div()
                                    .id("sidebar-nav-back-btn")
                                    .cursor_pointer()
                                    .px_1p5()
                                    .py_1()
                                    .rounded(t.small_radius())
                                    .bg(t.bg_elevated)
                                    .text_xs()
                                    .text_color(if self.nav_history.can_go_back() {
                                        t.fg
                                    } else {
                                        t.fg_subtle
                                    })
                                    .opacity(if self.nav_history.can_go_back() {
                                        1.0
                                    } else {
                                        0.45
                                    })
                                    .hover(|s| s.bg(t.surface_hover))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.navigate_back(cx);
                                    }))
                                    .child("‹"),
                            )
                            .child(
                                div()
                                    .id("sidebar-nav-fwd-btn")
                                    .cursor_pointer()
                                    .px_1p5()
                                    .py_1()
                                    .rounded(t.small_radius())
                                    .bg(t.bg_elevated)
                                    .text_xs()
                                    .text_color(if self.nav_history.can_go_forward() {
                                        t.fg
                                    } else {
                                        t.fg_subtle
                                    })
                                    .opacity(if self.nav_history.can_go_forward() {
                                        1.0
                                    } else {
                                        0.45
                                    })
                                    .hover(|s| s.bg(t.surface_hover))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.navigate_forward(cx);
                                    }))
                                    .child("›"),
                            )
                            .child(
                                div()
                                    .id("sidebar-refresh-btn")
                                    .cursor_pointer()
                                    .px_2()
                                    .py_1()
                                    .rounded(t.small_radius())
                                    .bg(t.bg_elevated)
                                    .text_xs()
                                    .text_color(if self.refreshing { t.accent } else { t.fg })
                                    .hover(|s| s.bg(t.surface_hover))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.refresh_all_feeds(cx);
                                    }))
                                    .child(if self.refreshing { "…" } else { "↻" }),
                            )
                            .child(
                                div()
                                    .id("sidebar-add-btn")
                                    .cursor_pointer()
                                    .px_2()
                                    .py_1()
                                    .rounded(t.small_radius())
                                    .bg(t.accent)
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(t.accent_fg)
                                    .hover(|s| s.opacity(0.9))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.active_modal = Some(ActiveModal::AddFeed);
                                        this.add_feed_url_input.update(cx, |i, cx| i.clear(window, cx));
                                        let h = this.add_feed_url_input.read(cx).focus_handle(cx);
                                        h.focus(window, cx);
                                        cx.notify();
                                    }))
                                    .child("+"),
                            ),
                    ),
            )
            // Scrollable navigation body
            .child(
                div()
                    .id("sidebar-scroll")
                    .flex_1()
                    .overflow_y_scroll()
                    .track_scroll(&self.sidebar_scroll)
                    .px_2()
                    .py_2p5()
                    .flex()
                    .flex_col()
                    .gap_3()
                    // Smart views
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .child(smart_nav_row(
                                "nav-all",
                                "☰",
                                "All Articles",
                                Some(self.counts.all),
                                false,
                                NavTarget::AllArticles,
                                cx,
                            ))
                            .child(smart_nav_row(
                                "nav-unread",
                                "●",
                                "Unread",
                                Some(self.counts.unread),
                                true,
                                NavTarget::Unread,
                                cx,
                            ))
                            .child(smart_nav_row(
                                "nav-starred",
                                "★",
                                "Starred",
                                Some(self.counts.starred),
                                false,
                                NavTarget::Starred,
                                cx,
                            ))
                            .child(smart_nav_row(
                                "nav-read-later",
                                "⚑",
                                "Read Later",
                                Some(self.counts.read_later),
                                false,
                                NavTarget::ReadLater,
                                cx,
                            )),
                    )
                    // Intelligence & Discovery
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .child(
                                div()
                                    .px_2()
                                    .pb_1()
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.fg_subtle)
                                    .child("INTELLIGENCE & DISCOVERY"),
                            )
                            .child(smart_nav_row(
                                "nav-briefing",
                                "✦",
                                "AI Daily Briefing",
                                None,
                                false,
                                NavTarget::AiBriefing,
                                cx,
                            ))
                            .child(smart_nav_row(
                                "nav-constellations",
                                "✧",
                                "Story Constellations",
                                None,
                                false,
                                NavTarget::Constellations,
                                cx,
                            ))
                            .child(smart_nav_row(
                                "nav-storylines",
                                "◈",
                                "Living Storylines",
                                Some(self.storylines.len()),
                                false,
                                NavTarget::Storylines,
                                cx,
                            ))
                            .child(smart_nav_row(
                                "nav-discover",
                                "◎",
                                "Discover & Catalog",
                                Some(self.catalog_entries.len()),
                                false,
                                NavTarget::Discover,
                                cx,
                            ))
                            .child(smart_nav_row(
                                "nav-dossiers",
                                "▤",
                                "Dossiers",
                                Some(self.dossiers.len()),
                                false,
                                NavTarget::Dossiers,
                                cx,
                            )),
                    )
                    // Pinned Storylines quick-access list
                    .when(self.storylines.iter().any(|s| s.is_pinned), |el| {
                        let pinned: Vec<_> = self
                            .storylines
                            .iter()
                            .filter(|s| s.is_pinned)
                            .take(6)
                            .collect();
                        let mut pinned_col = div().flex().flex_col().gap_0p5().child(
                            div()
                                .px_2()
                                .pb_0p5()
                                .text_xs()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(t.fg_subtle)
                                .child("PINNED STORYLINES"),
                        );
                        for s in pinned {
                            let sid = s.id;
                            let active = self.nav == NavTarget::Storylines
                                && self.selected_storyline_id == Some(sid);
                            let t_p = t.clone();
                            pinned_col = pinned_col.child(
                                div()
                                    .id(("sidebar-pinned-storyline", sid as usize))
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .px_2p5()
                                    .py_1()
                                    .rounded(t_p.small_radius())
                                    .bg(if active {
                                        t_p.accent_soft
                                    } else {
                                        gpui::transparent_black()
                                    })
                                    .hover(|st| {
                                        st.bg(if active {
                                            t_p.accent_soft
                                        } else {
                                            t_p.surface_hover
                                        })
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.open_storyline(sid, cx);
                                    }))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_1p5()
                                            .flex_1()
                                            .min_w(px(0.0))
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(t_p.yellow)
                                                    .child("★"),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(if active {
                                                        t_p.fg_bright
                                                    } else {
                                                        t_p.fg
                                                    })
                                                    .truncate()
                                                    .child(s.title.clone()),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(t_p.fg_subtle)
                                            .child(format!("{}", s.articles.len())),
                                    ),
                            );
                        }
                        el.child(pinned_col)
                    })
                    // Subscribed feeds tree
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .px_2()
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(t.fg_subtle)
                                            .child(format!("FEEDS ({})", self.feeds.len())),
                                    ),
                            )
                            .child(feed_tree),
                    ),
            )
            // Sidebar footer
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px_2p5()
                    .py_2()
                    .border_t_1()
                    .border_color(t.border_subtle)
                    .bg(t.bg_darker)
                    .child(
                        div()
                            .id("sidebar-settings-btn")
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .px_2()
                            .py_1()
                            .rounded(t.small_radius())
                            .text_xs()
                            .text_color(t.fg_muted)
                            .hover(|s| s.bg(t.surface_hover).text_color(t.fg_bright))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.agents = discover_agents();
                                this.active_modal = Some(ActiveModal::Settings);
                                cx.notify();
                            }))
                            .child("⚙ Settings"),
                    )
                    .child(
                        div()
                            .id("sidebar-shortcuts-btn")
                            .cursor_pointer()
                            .px_2()
                            .py_1()
                            .rounded(t.small_radius())
                            .text_xs()
                            .text_color(t.fg_muted)
                            .hover(|s| s.bg(t.surface_hover).text_color(t.fg_bright))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.active_modal = Some(ActiveModal::Shortcuts);
                                cx.notify();
                            }))
                            .child("? Keys"),
                    ),
            )
    }
}
