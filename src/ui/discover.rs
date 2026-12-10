use gpui::{Context, Window, div, prelude::*, px};

use crate::feeds::CATALOG_CATEGORIES;
use crate::models::CatalogEntry;
use crate::ui::app::OmafeedApp;

impl OmafeedApp {
    pub fn render_discover_view(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = self.theme.clone();
        let active_agent = self.active_agent_label();

        // Build category pills: "All" + canonical categories + any extra agent categories.
        let mut all_categories: Vec<(String, usize)> = Vec::new();
        let total_count: usize = self.catalog_categories.iter().map(|(_, c)| *c).sum();
        all_categories.push(("All".into(), total_count));

        for &cat in CATALOG_CATEGORIES {
            let count = self
                .catalog_categories
                .iter()
                .find(|(name, _)| name == cat)
                .map(|(_, c)| *c)
                .unwrap_or(0);
            all_categories.push((cat.to_string(), count));
        }
        for (name, count) in &self.catalog_categories {
            if !all_categories.iter().any(|(c, _)| c == name) {
                all_categories.push((name.clone(), *count));
            }
        }

        let mut pills = div().flex().flex_wrap().gap_1p5();
        for (cat_name, count) in all_categories {
            let active = self.selected_catalog_category == cat_name;
            let cat_clone = cat_name.clone();
            let t_p = t.clone();
            pills = pills.child(
                div()
                    .id(gpui::SharedString::from(format!("cat-pill-{cat_name}")))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .px_2p5()
                    .py_1()
                    .rounded(t_p.small_radius())
                    .border_1()
                    .border_color(if active { t_p.accent } else { t_p.border_subtle })
                    .bg(if active { t_p.accent } else { t_p.bg_dark })
                    .text_xs()
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(if active { t_p.accent_fg } else { t_p.fg })
                    .hover(|s| {
                        if active {
                            s
                        } else {
                            s.bg(t_p.surface_hover).text_color(t_p.fg_bright)
                        }
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.selected_catalog_category = cat_clone.clone();
                        this.reload_catalog(cx);
                    }))
                    .child(cat_name)
                    .child(
                        div()
                            .text_xs()
                            .opacity(0.75)
                            .child(format!("{count}")),
                    ),
            );
        }

        let selected_cat = self.selected_catalog_category.clone();
        let can_fill_single = selected_cat != "All";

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
                                .font_weight(gpui::FontWeight::BOLD)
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

        div()
            .flex()
            .flex_col()
            .flex_1()
            .h_full()
            .bg(t.bg)
            // Discover Header & Agent Search Hero
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .px_6()
                    .py_5()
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
                                            .font_weight(gpui::FontWeight::BOLD)
                                            .text_color(t.fg_bright)
                                            .child("Discover & Feed Catalog"),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(t.fg_muted)
                                            .child(format!(
                                                "Search topics or curate entire categories using your Omarchy agent ({active_agent})."
                                            )),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .when(can_fill_single, |el| {
                                        let cat_target = selected_cat.clone();
                                        el.child(
                                            div()
                                                .id("fill-single-cat-btn")
                                                .cursor_pointer()
                                                .px_3()
                                                .py_1p5()
                                                .rounded(t.small_radius())
                                                .bg(t.accent_soft)
                                                .border_1()
                                                .border_color(t.accent.opacity(0.45))
                                                .text_xs()
                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                .text_color(t.accent)
                                                .hover(|s| s.opacity(0.85))
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.fill_category_with_agent(
                                                        cat_target.clone(),
                                                        cx,
                                                    );
                                                }))
                                                .child(format!("✦ Fill \"{selected_cat}\"")),
                                        )
                                    })
                                    .child(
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
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(t.magenta)
                                            .hover(|s| s.opacity(0.85))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.fill_entire_catalog_with_agent(cx);
                                            }))
                                            .child("✦ Fill Catalog with Agent"),
                                    ),
                            ),
                    )
                    // Search + Direct URL bar
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(div().flex_1().child(self.discover_input.clone()))
                            .child(
                                div()
                                    .id("discover-agent-search-btn")
                                    .cursor_pointer()
                                    .px_3p5()
                                    .py_1p5()
                                    .rounded(t.small_radius())
                                    .bg(t.accent)
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.accent_fg)
                                    .hover(|s| s.opacity(0.9))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let q =
                                            this.discover_input.read(cx).text().trim().to_string();
                                        if !q.is_empty() {
                                            this.search_discover_with_agent(q, cx);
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
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(t.magenta)
                                .child(format!("✦ {msg}")),
                        )
                    })
                    // Category pills
                    .child(pills),
            )
            // Scrollable Catalog Body
            .child(
                div()
                    .id("discover-scroll")
                    .flex_1()
                    .overflow_y_scroll()
                    .track_scroll(&self.discover_scroll)
                    .p_6()
                    .flex()
                    .flex_col()
                    .gap_6()
                    .when(!self.agent_search_results.is_empty(), |el| {
                        el.child(agent_results_section)
                    })
                    .child(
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
                                            .text_xs()
                                            .font_weight(gpui::FontWeight::BOLD)
                                            .text_color(t.fg_subtle)
                                            .child(format!(
                                                "{} CATALOG ({} FEEDS)",
                                                self.selected_catalog_category.to_uppercase(),
                                                self.catalog_entries.len()
                                            )),
                                    ),
                            )
                            .child(catalog_grid),
                    ),
            )
    }

    fn render_catalog_card(&self, entry: &CatalogEntry, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme.clone();
        let norm_url = entry.url.trim_end_matches('/').to_lowercase();
        let is_subbed = self.subscribed_urls.contains(&norm_url);
        let is_agent = entry.source.starts_with("agent:");
        let entry_clone = entry.clone();
        let initial = entry
            .title
            .chars()
            .next()
            .unwrap_or('F')
            .to_uppercase()
            .to_string();

        let mut tags_row = div().flex().flex_wrap().gap_1();
        for tag in entry.tags.iter().take(4) {
            tags_row = tags_row.child(
                div()
                    .text_xs()
                    .px_1p5()
                    .py_0p5()
                    .rounded(t.small_radius())
                    .bg(t.bg_elevated)
                    .text_color(t.fg_muted)
                    .child(format!("#{tag}")),
            );
        }

        div()
            .flex()
            .flex_col()
            .justify_between()
            .w(px(345.0))
            .p_4()
            .gap_3()
            .rounded(t.radius())
            .bg(t.bg_dark)
            .border_1()
            .border_color(if is_agent {
                t.magenta.opacity(0.35)
            } else {
                t.border_subtle
            })
            .hover(|s| s.border_color(t.accent).bg(t.bg_elevated))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    // Header row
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
                                    .gap_2p5()
                                    .min_w(px(0.0))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .w(px(30.0))
                                            .h(px(30.0))
                                            .flex_shrink_0()
                                            .rounded(t.small_radius())
                                            .bg(if is_agent {
                                                t.magenta.opacity(0.2)
                                            } else {
                                                t.accent_soft
                                            })
                                            .text_color(if is_agent { t.magenta } else { t.accent })
                                            .text_sm()
                                            .font_weight(gpui::FontWeight::BOLD)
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
                                                    .font_weight(gpui::FontWeight::SEMIBOLD)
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
                            .child(
                                div()
                                    .text_xs()
                                    .px_1p5()
                                    .py_0p5()
                                    .rounded(t.small_radius())
                                    .bg(if entry.verified {
                                        t.green.opacity(0.15)
                                    } else {
                                        t.yellow.opacity(0.15)
                                    })
                                    .text_color(if entry.verified { t.green } else { t.yellow })
                                    .child(if is_agent {
                                        format!("✦ {}", entry.source.trim_start_matches("agent:"))
                                    } else {
                                        "✓ Curated".into()
                                    }),
                            ),
                    )
                    // Description
                    .child(
                        div()
                            .text_xs()
                            .line_height(px(18.0))
                            .text_color(t.fg_muted)
                            .child(if entry.description.is_empty() {
                                entry.url.clone()
                            } else {
                                entry.description.clone()
                            }),
                    )
                    .child(tags_row),
            )
            // Bottom action row
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .pt_2()
                    .border_t_1()
                    .border_color(t.border_subtle)
                    .child(
                        div()
                            .text_xs()
                            .text_color(t.fg_subtle)
                            .truncate()
                            .max_w(px(195.0))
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
                            .px_3()
                            .py_1()
                            .rounded(t.small_radius())
                            .bg(if is_subbed {
                                t.green.opacity(0.16)
                            } else {
                                t.accent
                            })
                            .text_xs()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(if is_subbed { t.green } else { t.accent_fg })
                            .hover(|s| s.opacity(0.88))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if !is_subbed {
                                    this.subscribe_catalog_entry(entry_clone.clone(), cx);
                                }
                            }))
                            .child(if is_subbed { "✓ Subscribed" } else { "+ Subscribe" }),
                    ),
            )
    }
}
