use std::collections::{BTreeMap, HashSet};

use gpui::{Context, FontWeight, MouseButton, MouseDownEvent, Window, div, point, prelude::*, px};

use crate::catalog::CATALOG_GROUPS;
use crate::models::CatalogEntry;
use crate::ui::app::OmafeedsApp;
use crate::ui::context_menu::ContextMenuTarget;

impl OmafeedsApp {
    pub fn render_discover_view(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = self.theme.clone();
        let active_agent = self.active_agent_label();
        let current_query = self.discover_input.read(cx).text().trim().to_string();
        let total_count: usize = self.catalog_categories.iter().map(|(_, c)| *c).sum();

        // Map category -> count for O(1) lookups.
        let mut counts_map: BTreeMap<&str, usize> = BTreeMap::new();
        for (name, count) in &self.catalog_categories {
            counts_map.insert(name.as_str(), *count);
        }

        // Track canonical categories so any custom agent-created categories appear cleanly too.
        let mut canonical_set: HashSet<&str> = HashSet::new();

        // --- Left Category Directory (Feedly-style grouped topic tree) ---
        let mut cat_tree = div()
            .id("discover-cats-scroll")
            .flex()
            .flex_col()
            .w(px(236.0))
            .flex_shrink_0()
            .h_full()
            .overflow_y_scroll()
            .track_scroll(&self.discover_cats_scroll)
            .bg(t.bg_dark)
            .border_r_1()
            .border_color(t.border_subtle)
            .px_2p5()
            .py_3()
            .gap_3();

        // "All Topics" row
        let all_active = self.selected_catalog_category == "All";
        cat_tree = cat_tree.child(
            div()
                .id("disc-cat-all")
                .cursor_pointer()
                .flex()
                .items_center()
                .justify_between()
                .px_2p5()
                .py_1p5()
                .rounded(t.small_radius())
                .bg(if all_active {
                    t.accent
                } else {
                    t.bg_elevated
                })
                .text_color(if all_active { t.accent_fg } else { t.fg_bright })
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.selected_catalog_category = "All".into();
                    this.discover_scroll.set_offset(point(px(0.0), px(0.0)));
                    this.reload_catalog(cx);
                    this.record_nav_history();
                }))
                .child("All Topics")
                .child(format!("{total_count}")),
        );

        for group in CATALOG_GROUPS {
            let mut group_el = div().flex().flex_col().gap_0p5().child(
                div()
                    .px_2()
                    .pb_1()
                    .text_xs()
                    .font_weight(FontWeight::BOLD)
                    .text_color(t.fg_subtle)
                    .child(group.name.to_uppercase()),
            );

            for &cat in group.categories {
                canonical_set.insert(cat);
                let count = counts_map.get(cat).copied().unwrap_or(0);
                let active = self.selected_catalog_category == cat;
                let cat_owned = cat.to_string();
                let t_c = t.clone();

                group_el = group_el.child(
                    div()
                        .id(gpui::SharedString::from(format!("disc-cat-{cat}")))
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_1()
                        .px_2()
                        .py_1()
                        .rounded(t_c.small_radius())
                        .bg(if active {
                            t_c.accent_soft
                        } else {
                            gpui::transparent_black()
                        })
                        .hover(|s| {
                            s.bg(if active {
                                t_c.accent_soft
                            } else {
                                t_c.surface_hover
                            })
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.selected_catalog_category = cat_owned.clone();
                            this.discover_scroll.set_offset(point(px(0.0), px(0.0)));
                            this.reload_catalog(cx);
                            this.record_nav_history();
                        }))
                        .child(
                            div()
                                .text_xs()
                                .when(active, |d| {
                                    d.font_weight(FontWeight::SEMIBOLD).text_color(t_c.accent)
                                })
                                .when(!active, |d| d.text_color(t_c.fg))
                                .truncate()
                                .child(cat),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(if active { t_c.accent } else { t_c.fg_subtle })
                                .child(format!("{count}")),
                        ),
                );
            }

            cat_tree = cat_tree.child(group_el);
        }

        // Extra agent-created categories outside the canonical groups
        let extra_cats: Vec<(String, usize)> = self
            .catalog_categories
            .iter()
            .filter(|(name, _)| !canonical_set.contains(name.as_str()))
            .cloned()
            .collect();

        if !extra_cats.is_empty() {
            let mut extra_el = div().flex().flex_col().gap_0p5().child(
                div()
                    .px_2()
                    .pb_1()
                    .text_xs()
                    .font_weight(FontWeight::BOLD)
                    .text_color(t.magenta)
                    .child("✦ AGENT TOPICS"),
            );
            for (cat, count) in extra_cats {
                let active = self.selected_catalog_category == cat;
                let cat_owned = cat.clone();
                let t_c = t.clone();
                extra_el = extra_el.child(
                    div()
                        .id(gpui::SharedString::from(format!("disc-extra-{cat}")))
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .justify_between()
                        .px_2()
                        .py_1()
                        .rounded(t_c.small_radius())
                        .bg(if active {
                            t_c.accent_soft
                        } else {
                            gpui::transparent_black()
                        })
                        .hover(|s| s.bg(t_c.surface_hover))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.selected_catalog_category = cat_owned.clone();
                            this.discover_scroll.set_offset(point(px(0.0), px(0.0)));
                            this.reload_catalog(cx);
                            this.record_nav_history();
                        }))
                        .child(
                            div()
                                .text_xs()
                                .text_color(if active { t_c.accent } else { t_c.fg })
                                .truncate()
                                .child(cat),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(t_c.fg_subtle)
                                .child(format!("{count}")),
                        ),
                );
            }
            cat_tree = cat_tree.child(extra_el);
        }

        // --- Popular tags for the currently visible catalog slice (Feedly "Related Topics") ---
        let mut tag_counts: BTreeMap<String, usize> = BTreeMap::new();
        for entry in &self.catalog_entries {
            for tag in &entry.tags {
                *tag_counts.entry(tag.clone()).or_insert(0) += 1;
            }
        }
        let mut top_tags: Vec<(String, usize)> = tag_counts.into_iter().collect();
        top_tags.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));

        let mut tag_strip = div().flex().flex_wrap().items_center().gap_1p5();
        for (tag, _) in top_tags.into_iter().take(12) {
            let tag_clone = tag.clone();
            let active_tag = current_query.trim_start_matches('#').eq_ignore_ascii_case(&tag);
            let t_t = t.clone();
            tag_strip = tag_strip.child(
                div()
                    .id(gpui::SharedString::from(format!("rel-tag-{tag}")))
                    .cursor_pointer()
                    .px_2()
                    .py_0p5()
                    .rounded(t_t.small_radius())
                    .border_1()
                    .border_color(if active_tag {
                        t_t.accent
                    } else {
                        t_t.border_subtle
                    })
                    .bg(if active_tag {
                        t_t.accent_soft
                    } else {
                        t_t.bg_elevated
                    })
                    .text_xs()
                    .text_color(if active_tag {
                        t_t.accent
                    } else {
                        t_t.fg_muted
                    })
                    .hover(|s| s.border_color(t_t.accent).text_color(t_t.fg_bright))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if active_tag {
                            this.discover_input.update(cx, |i, cx| i.clear(window, cx));
                        } else {
                            this.discover_input
                                .update(cx, |i, cx| i.set_text(format!("#{tag_clone}"), cx));
                        }
                        this.reload_catalog(cx);
                    }))
                    .child(format!("#{tag}")),
            );
        }

        let selected_cat = self.selected_catalog_category.clone();
        let is_specific_cat = selected_cat != "All";
        let unsubscribed_in_cat = self
            .catalog_entries
            .iter()
            .filter(|e| {
                !self
                    .subscribed_urls
                    .contains(&e.url.trim_end_matches('/').to_lowercase())
            })
            .count();

        let mut catalog_grid = div().flex().flex_wrap().gap_3p5().w_full();
        for entry in &self.catalog_entries {
            catalog_grid = catalog_grid.child(self.render_catalog_card(entry, cx));
        }

        let mut agent_results_section = div().flex().flex_col().gap_2p5();
        if !self.agent_search_results.is_empty() {
            let mut results_grid = div().flex().flex_wrap().gap_3p5().w_full();
            for entry in &self.agent_search_results {
                results_grid = results_grid.child(self.render_catalog_card(entry, cx));
            }
            agent_results_section = agent_results_section
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::BOLD)
                                .text_color(t.magenta)
                                .child(format!(
                                    "✦ LATEST AGENT SEARCH RESULTS ({})",
                                    self.agent_search_results.len()
                                )),
                        )
                        .child(
                            div()
                                .id("clear-agent-results")
                                .cursor_pointer()
                                .text_xs()
                                .text_color(t.fg_muted)
                                .hover(|s| s.text_color(t.fg_bright))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.agent_search_results.clear();
                                    cx.notify();
                                }))
                                .child("Clear"),
                        ),
                )
                .child(results_grid);
        }

        // --- Right Discover Content Area ---
        let right_pane = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.0))
            .h_full()
            .bg(t.bg)
            // Top Search + Agent Actions Header
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2p5()
                    .px_5()
                    .py_4()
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
                                    .flex_col()
                                    .gap_0p5()
                                    .child(
                                        div()
                                            .text_lg()
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(t.fg_bright)
                                            .child(if is_specific_cat {
                                                selected_cat.clone()
                                            } else {
                                                "Discover & Feed Catalog".into()
                                            }),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(t.fg_muted)
                                            .child(format!(
                                                "{} feeds in view · {} total across {} topics · Omarchy agent: {active_agent}",
                                                self.catalog_entries.len(),
                                                total_count,
                                                self.catalog_categories.len()
                                            )),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .id("sync-community-dir-btn")
                                            .cursor_pointer()
                                            .px_3()
                                            .py_1p5()
                                            .rounded(t.small_radius())
                                            .bg(t.bg_elevated)
                                            .border_1()
                                            .border_color(t.border_subtle)
                                            .text_xs()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(t.fg)
                                            .hover(|s| s.bg(t.surface_hover).text_color(t.fg_bright))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.sync_community_directories(cx);
                                            }))
                                            .child("↓ Sync Free Directory"),
                                    )
                                    .when(is_specific_cat && unsubscribed_in_cat > 0, |el| {
                                        let cat_bundle = selected_cat.clone();
                                        el.child(
                                            div()
                                                .id("follow-bundle-btn")
                                                .cursor_pointer()
                                                .px_3()
                                                .py_1p5()
                                                .rounded(t.small_radius())
                                                .bg(t.accent)
                                                .text_xs()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(t.accent_fg)
                                                .hover(|s| s.opacity(0.9))
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.subscribe_category_bundle(
                                                        cat_bundle.clone(),
                                                        cx,
                                                    );
                                                }))
                                                .child(format!("+ Follow Bundle ({unsubscribed_in_cat})")),
                                        )
                                    })
                                    .when(is_specific_cat, |el| {
                                        let cat_target = selected_cat.clone();
                                        el.child(
                                            div()
                                                .id("fill-single-cat-btn")
                                                .cursor_pointer()
                                                .px_3()
                                                .py_1p5()
                                                .rounded(t.small_radius())
                                                .bg(t.magenta.opacity(0.18))
                                                .border_1()
                                                .border_color(t.magenta.opacity(0.45))
                                                .text_xs()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(t.magenta)
                                                .hover(|s| s.opacity(0.85))
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.fill_category_with_agent(
                                                        cat_target.clone(),
                                                        cx,
                                                    );
                                                }))
                                                .child(format!("✦ Expand with {active_agent}")),
                                        )
                                    })
                                    .when(!is_specific_cat, |el| {
                                        el.child(
                                            div()
                                                .id("fill-all-catalog-btn")
                                                .cursor_pointer()
                                                .px_3()
                                                .py_1p5()
                                                .rounded(t.small_radius())
                                                .bg(t.magenta.opacity(0.18))
                                                .border_1()
                                                .border_color(t.magenta.opacity(0.45))
                                                .text_xs()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(t.magenta)
                                                .hover(|s| s.opacity(0.85))
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.fill_entire_catalog_with_agent(cx);
                                                }))
                                                .child("✦ Fill Catalog with Agent"),
                                        )
                                    }),
                            ),
                    )
                    // Search + Agent Search + Direct URL bar
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(div().flex_1().child(self.discover_input.clone()))
                            .when(!current_query.is_empty(), |el| {
                                el.child(
                                    div()
                                        .id("discover-clear-search")
                                        .cursor_pointer()
                                        .px_2p5()
                                        .py_1p5()
                                        .rounded(t.small_radius())
                                        .bg(t.bg_elevated)
                                        .text_xs()
                                        .text_color(t.fg_muted)
                                        .hover(|s| s.text_color(t.fg_bright))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.discover_input.update(cx, |i, cx| i.clear(window, cx));
                                            this.reload_catalog(cx);
                                        }))
                                        .child("✕ Clear"),
                                )
                            })
                            .child(
                                div()
                                    .id("discover-agent-search-btn")
                                    .cursor_pointer()
                                    .px_3p5()
                                    .py_1p5()
                                    .rounded(t.small_radius())
                                    .bg(t.accent)
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(t.accent_fg)
                                    .hover(|s| s.opacity(0.9))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let q =
                                            this.discover_input.read(cx).text().trim().to_string();
                                        if !q.is_empty() {
                                            this.search_discover_with_agent(q, true, cx);
                                        }
                                    }))
                                    .child(format!("✦ Search with {active_agent}")),
                            )
                            .child(
                                div()
                                    .id("discover-direct-sub-btn")
                                    .cursor_pointer()
                                    .px_3()
                                    .py_1p5()
                                    .rounded(t.small_radius())
                                    .bg(t.bg_elevated)
                                    .border_1()
                                    .border_color(t.border_subtle)
                                    .text_xs()
                                    .text_color(t.fg)
                                    .hover(|s| s.bg(t.surface_hover).text_color(t.fg_bright))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let raw =
                                            this.discover_input.read(cx).text().trim().to_string();
                                        if !raw.is_empty() {
                                            this.add_feed_url_input
                                                .update(cx, |i, cx| i.set_text(raw, cx));
                                            let cat = if this.selected_catalog_category == "All" {
                                                "General".to_string()
                                            } else {
                                                this.selected_catalog_category.clone()
                                            };
                                            this.add_feed_category_input
                                                .update(cx, |i, cx| i.set_text(cat, cx));
                                            this.submit_add_feed(cx);
                                        }
                                    }))
                                    .child("+ Subscribe URL"),
                            ),
                    )
                    // Related topics / tag filter strip
                    .child(tag_strip)
                    // Busy progress banner
                    .when_some(self.discover_busy.clone(), |el, msg| {
                        el.child(
                            div()
                                .px_3()
                                .py_2()
                                .rounded(t.small_radius())
                                .bg(t.magenta.opacity(0.14))
                                .border_1()
                                .border_color(t.magenta.opacity(0.4))
                                .text_xs()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(t.magenta)
                                .child(format!("✦ {msg}")),
                        )
                    }),
            )
            // Scrollable Catalog Grid
            .child(
                div()
                    .id("discover-scroll")
                    .flex_1()
                    .overflow_y_scroll()
                    .track_scroll(&self.discover_scroll)
                    .p_5()
                    .flex()
                    .flex_col()
                    .gap_5()
                    .when(!self.agent_search_results.is_empty(), |el| {
                        el.child(agent_results_section)
                    })
                    .when(self.catalog_entries.is_empty(), |el| {
                        let q_copy = current_query.clone();
                        el.child(
                            div()
                                .flex()
                                .flex_col()
                                .items_center()
                                .justify_center()
                                .gap_3()
                                .py_12()
                                .child(
                                    div()
                                        .text_base()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(t.fg_bright)
                                        .child("No local catalog feeds match that filter"),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(t.fg_muted)
                                        .child(format!(
                                            "Ask {active_agent} to search the web for fresh RSS feeds on \"{q_copy}\"!"
                                        )),
                                )
                                .when(!q_copy.is_empty(), |d| {
                                    d.child(
                                        div()
                                            .id("empty-agent-search")
                                            .cursor_pointer()
                                            .px_4()
                                            .py_2()
                                            .rounded(t.small_radius())
                                            .bg(t.accent)
                                            .text_xs()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(t.accent_fg)
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.search_discover_with_agent(
                                                    q_copy.clone(),
                                                    true,
                                                    cx,
                                                );
                                            }))
                                            .child(format!("✦ Find Feeds with {active_agent}")),
                                    )
                                }),
                        )
                    })
                    .when(!self.catalog_entries.is_empty(), |el| el.child(catalog_grid)),
            );

        div()
            .flex()
            .flex_row()
            .flex_1()
            .min_w(px(0.0))
            .h_full()
            .child(cat_tree)
            .child(right_pane)
    }

    fn render_catalog_card(&self, entry: &CatalogEntry, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme.clone();
        let norm_url = entry.url.trim_end_matches('/').to_lowercase();
        let is_subbed = self.subscribed_urls.contains(&norm_url);
        let is_agent = entry.source.starts_with("agent:");
        let entry_clone = entry.clone();
        let entry_for_ctx = entry.clone();
        let mid_url = if !entry.site_url.trim().is_empty() {
            entry.site_url.clone()
        } else {
            entry.url.clone()
        };
        let initial = entry
            .title
            .chars()
            .next()
            .unwrap_or('F')
            .to_uppercase()
            .to_string();

        let mut tags_row = div().flex().flex_wrap().gap_1();
        for tag in entry.tags.iter().take(4) {
            let tag_click = tag.clone();
            let t_tag = t.clone();
            tags_row = tags_row.child(
                div()
                    .id(gpui::SharedString::from(format!(
                        "card-tag-{}-{tag}",
                        entry.url
                    )))
                    .cursor_pointer()
                    .text_xs()
                    .px_1p5()
                    .py_0p5()
                    .rounded(t_tag.small_radius())
                    .bg(t_tag.bg_elevated)
                    .text_color(t_tag.fg_muted)
                    .hover(|s| s.bg(t_tag.accent_soft).text_color(t_tag.accent))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.discover_input
                            .update(cx, |i, cx| i.set_text(format!("#{tag_click}"), cx));
                        this.selected_catalog_category = "All".into();
                        this.reload_catalog(cx);
                    }))
                    .child(format!("#{tag}")),
            );
        }

        div()
            .id(gpui::SharedString::from(format!("cat-card-{}", entry.url)))
            .flex()
            .flex_col()
            .justify_between()
            .w(px(276.0))
            .p_3p5()
            .gap_2p5()
            .rounded(t.radius())
            .bg(t.bg_dark)
            .border_1()
            .border_color(if is_agent {
                t.magenta.opacity(0.35)
            } else {
                t.border_subtle
            })
            .hover(|s| s.border_color(t.accent).bg(t.bg_elevated))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    this.open_context_menu(
                        ev.position,
                        ContextMenuTarget::CatalogFeed {
                            entry: entry_for_ctx.clone(),
                            is_subscribed: is_subbed,
                        },
                        cx,
                    );
                }),
            )
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.open_article_in_browser(&mid_url, cx);
                }),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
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
                                    .gap_2()
                                    .min_w(px(0.0))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .w(px(28.0))
                                            .h(px(28.0))
                                            .flex_shrink_0()
                                            .rounded(t.small_radius())
                                            .bg(if is_agent {
                                                t.magenta.opacity(0.2)
                                            } else {
                                                t.accent_soft
                                            })
                                            .text_color(if is_agent { t.magenta } else { t.accent })
                                            .text_xs()
                                            .font_weight(FontWeight::BOLD)
                                            .child(initial),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .min_w(px(0.0))
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(t.fg_bright)
                                                    .truncate()
                                                    .child(entry.title.clone()),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(t.fg_subtle)
                                                    .truncate()
                                                    .child(entry.category.clone()),
                                            ),
                                    ),
                            )
                            .when(is_agent, |el| {
                                el.child(
                                    div()
                                        .text_xs()
                                        .px_1p5()
                                        .py_0p5()
                                        .rounded(t.small_radius())
                                        .bg(t.magenta.opacity(0.15))
                                        .text_color(t.magenta)
                                        .child(format!(
                                            "✦ {}",
                                            entry.source.trim_start_matches("agent:")
                                        )),
                                )
                            }),
                    )
                    .child(
                        div()
                            .text_xs()
                            .line_height(px(17.0))
                            .text_color(t.fg_muted)
                            .child(if entry.description.is_empty() {
                                entry.url.clone()
                            } else {
                                entry.description.clone()
                            }),
                    )
                    .child(tags_row),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .pt_2()
                    .border_t_1()
                    .border_color(t.border_subtle)
                    .child(
                        div()
                            .text_xs()
                            .text_color(t.fg_subtle)
                            .truncate()
                            .flex_1()
                            .min_w(px(0.0))
                            .child(
                                entry
                                    .url
                                    .trim_start_matches("https://")
                                    .trim_start_matches("http://")
                                    .to_string(),
                            ),
                    )
                    .child(
                        div()
                            .id(gpui::SharedString::from(format!("cat-sub-{}", entry.url)))
                            .cursor_pointer()
                            .flex_shrink_0()
                            .px_2p5()
                            .py_1()
                            .rounded(t.small_radius())
                            .bg(if is_subbed {
                                t.green.opacity(0.16)
                            } else {
                                t.accent
                            })
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(if is_subbed { t.green } else { t.accent_fg })
                            .hover(|s| s.opacity(0.88))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if !is_subbed {
                                    this.subscribe_catalog_entry(entry_clone.clone(), cx);
                                }
                            }))
                            .child(if is_subbed { "✓ Subscribed" } else { "+ Follow" }),
                    ),
            )
    }
}
