use std::collections::{BTreeMap, HashSet};

use gpui::{Context, FontWeight, MouseButton, MouseDownEvent, Window, div, point, prelude::*, px};

use crate::catalog::{CATALOG_GROUPS, starter_packs, youtube_shorts_free_url};
use crate::models::{CatalogEntry, CatalogSourceKind};
use crate::ui::app::{DiscoverLens, OmafeedsApp};
use crate::ui::category_mark::{category_color, category_mark, category_mark_sized, category_soft};
use crate::ui::context_menu::ContextMenuTarget;
use crate::ui::layout::{LayoutMetrics, balanced_grid};

impl OmafeedsApp {
    pub fn render_discover_view(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = self.theme.clone();
        let layout = LayoutMetrics::from_window(window, self.focus_mode);
        let feed_cols = layout.discover_card_columns(270.0, 5);
        let hub_cols = layout.discover_card_columns(220.0, 6);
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
            .w(px(layout.discover_cats_width))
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
                let cat_color = category_color(cat, &t_c);
                let cat_soft = category_soft(cat, &t_c);
                let cat_hover = t_c.surface_hover;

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
                            cat_soft
                        } else {
                            gpui::transparent_black()
                        })
                        .hover(move |s| {
                            s.bg(if active { cat_soft } else { cat_hover })
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.selected_catalog_category = cat_owned.clone();
                            this.discover_scroll.set_offset(point(px(0.0), px(0.0)));
                            this.reload_catalog(cx);
                            this.record_nav_history();
                        }))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1p5()
                                .min_w(px(0.0))
                                .flex_1()
                                .child(category_mark(cat, &t_c))
                                .child(
                                    div()
                                        .text_xs()
                                        .when(active, |d| {
                                            d.font_weight(FontWeight::SEMIBOLD).text_color(cat_color)
                                        })
                                        .when(!active, |d| d.text_color(t_c.fg))
                                        .truncate()
                                        .child(cat),
                                ),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(if active { cat_color } else { t_c.fg_subtle })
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
                let cat_color = category_color(&cat, &t_c);
                let cat_soft = category_soft(&cat, &t_c);
                let cat_hover = t_c.surface_hover;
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
                            cat_soft
                        } else {
                            gpui::transparent_black()
                        })
                        .hover(move |s| {
                            s.bg(if active { cat_soft } else { cat_hover })
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.selected_catalog_category = cat_owned.clone();
                            this.discover_scroll.set_offset(point(px(0.0), px(0.0)));
                            this.reload_catalog(cx);
                            this.record_nav_history();
                        }))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1p5()
                                .min_w(px(0.0))
                                .flex_1()
                                .child(category_mark(&cat, &t_c))
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(if active { cat_color } else { t_c.fg })
                                        .truncate()
                                        .child(cat.clone()),
                                ),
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
        let active_lens = self.discover_lens;
        let show_newsstand_home =
            !is_specific_cat && current_query.is_empty() && active_lens == DiscoverLens::Newsstand;

        let filtered_entries: Vec<&CatalogEntry> = self
            .catalog_entries
            .iter()
            .filter(|e| match active_lens {
                DiscoverLens::Newsstand => true,
                DiscoverLens::Featured => e.featured,
                DiscoverLens::Popular => e.popularity >= 85 || e.featured,
                DiscoverLens::YouTube => e.source_kind == CatalogSourceKind::YouTube,
                DiscoverLens::Publications => {
                    matches!(
                        e.source_kind,
                        CatalogSourceKind::Publication | CatalogSourceKind::Community
                    )
                }
                DiscoverLens::Newsletters => {
                    matches!(
                        e.source_kind,
                        CatalogSourceKind::Newsletter | CatalogSourceKind::Podcast
                    )
                }
            })
            .collect();

        let unsubscribed_entries: Vec<CatalogEntry> = filtered_entries
            .iter()
            .filter(|e| {
                let norm = e.url.trim_end_matches('/').to_lowercase();
                let alt = youtube_shorts_free_url(&e.url)
                    .map(|u| u.trim_end_matches('/').to_lowercase());
                !self.subscribed_urls.contains(&norm)
                    && !alt
                        .as_ref()
                        .is_some_and(|a| self.subscribed_urls.contains(a))
            })
            .map(|e| (*e).clone())
            .collect();
        let unsubscribed_in_cat = unsubscribed_entries.len();

        let catalog_cards: Vec<gpui::AnyElement> = filtered_entries
            .iter()
            .map(|entry| self.render_catalog_card("grid", entry, cx).into_any_element())
            .collect();
        let catalog_grid = balanced_grid(catalog_cards, feed_cols, 14.0);

        // --- Newsstand Lens Strip ---
        let mut lens_strip = div().flex().flex_wrap().items_center().justify_between().gap_2();
        let mut lens_pills = div().flex().flex_wrap().items_center().gap_1p5();
        for lens in DiscoverLens::all() {
            let active = active_lens == lens;
            let t_l = t.clone();
            lens_pills = lens_pills.child(
                div()
                    .id(gpui::SharedString::from(format!("discover-lens-{lens:?}")))
                    .cursor_pointer()
                    .px_2p5()
                    .py_1()
                    .rounded(t_l.small_radius())
                    .border_1()
                    .border_color(if active {
                        t_l.accent
                    } else {
                        t_l.border_subtle
                    })
                    .bg(if active {
                        t_l.accent
                    } else {
                        t_l.bg_elevated
                    })
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(if active { t_l.accent_fg } else { t_l.fg })
                    .hover(|s| {
                        s.bg(if active {
                            t_l.accent
                        } else {
                            t_l.surface_hover
                        })
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.discover_lens = lens;
                        this.discover_scroll.set_offset(point(px(0.0), px(0.0)));
                        cx.notify();
                    }))
                    .child(lens.label()),
            );
        }

        let no_shorts = self.youtube_no_shorts;
        let lens_controls = div()
            .flex()
            .items_center()
            .gap_1p5()
            .child(
                div()
                    .id("discover-toggle-no-shorts")
                    .cursor_pointer()
                    .px_2()
                    .py_1()
                    .rounded(t.small_radius())
                    .border_1()
                    .border_color(if no_shorts { t.green } else { t.border_subtle })
                    .bg(if no_shorts {
                        t.green.opacity(0.16)
                    } else {
                        t.bg_elevated
                    })
                    .text_xs()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(if no_shorts { t.green } else { t.fg_muted })
                    .hover(|s| s.border_color(t.accent).text_color(t.fg_bright))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.youtube_no_shorts = !this.youtube_no_shorts;
                        this.status_message = Some(if this.youtube_no_shorts {
                            "YouTube creator follows will use Shorts-free UULF feeds".into()
                        } else {
                            "YouTube creator follows will use standard channel feeds".into()
                        });
                        cx.notify();
                    }))
                    .child(if no_shorts {
                        "✓ No YT Shorts"
                    } else {
                        "No YT Shorts"
                    }),
            )
            .child(
                div()
                    .id("discover-sync-my-feeds")
                    .cursor_pointer()
                    .px_2()
                    .py_1()
                    .rounded(t.small_radius())
                    .border_1()
                    .border_color(t.border_subtle)
                    .bg(t.bg_elevated)
                    .text_xs()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.fg_muted)
                    .hover(|s| s.border_color(t.accent).text_color(t.fg_bright))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.sync_subscriptions_to_catalog(cx);
                    }))
                    .child("↑ Add My Feeds"),
            );
        lens_strip = lens_strip.child(lens_pills).child(lens_controls);

        // --- Novel Newsstand Home Sections (Starter Packs + YouTube Creators + Topic Hubs) ---
        let mut newsstand_home = div().flex().flex_col().gap_6().w_full();
        if show_newsstand_home {
            // 1. Curated Starter Packs
            let packs = starter_packs();
            let mut pack_cards: Vec<gpui::AnyElement> = Vec::with_capacity(packs.len());
            for (idx, pack) in packs.iter().enumerate() {
                let pack_accent = match idx % 5 {
                    0 => t.accent,
                    1 => t.magenta,
                    2 => t.green,
                    3 => t.yellow,
                    _ => t.red,
                };
                let total_in_pack = pack.feed_urls.len();
                let followed_in_pack = pack
                    .feed_urls
                    .iter()
                    .filter(|u| {
                        let norm = u.trim_end_matches('/').to_lowercase();
                        let alt = youtube_shorts_free_url(u)
                            .map(|s| s.trim_end_matches('/').to_lowercase());
                        self.subscribed_urls.contains(&norm)
                            || alt.as_ref().is_some_and(|a| self.subscribed_urls.contains(a))
                    })
                    .count();
                let all_followed = followed_in_pack >= total_in_pack;
                let pack_id = pack.id.to_string();
                let remaining = total_in_pack.saturating_sub(followed_in_pack);

                pack_cards.push(
                    div()
                        .id(gpui::SharedString::from(format!("starter-pack-{}", pack.id)))
                        .flex()
                        .flex_col()
                        .justify_between()
                        .w_full()
                        .h_full()
                        .rounded(t.radius())
                        .bg(t.bg_dark)
                        .border_1()
                        .border_color(t.border_subtle)
                        .overflow_hidden()
                        .hover(|s| s.border_color(pack_accent).bg(t.bg_elevated))
                        .child(
                            div()
                                .h(px(4.0))
                                .w_full()
                                .rounded_t(t.inner_radius())
                                .bg(pack_accent),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_2()
                                .p_3p5()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_weight(FontWeight::BOLD)
                                                .px_1p5()
                                                .py_0p5()
                                                .rounded(t.small_radius())
                                                .bg(pack_accent.opacity(0.16))
                                                .text_color(pack_accent)
                                                .child(pack.badge),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(t.fg_subtle)
                                                .child(format!("{followed_in_pack}/{total_in_pack} following")),
                                        ),
                                )
                                .child(
                                    div()
                                        .text_sm()
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(t.fg_bright)
                                        .child(pack.title),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .line_height(px(16.0))
                                        .text_color(t.fg_muted)
                                        .child(pack.subtitle),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .px_3p5()
                                .py_2p5()
                                .border_t_1()
                                .border_color(t.border_subtle)
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(t.fg_subtle)
                                        .child(format!("{total_in_pack} verified sources")),
                                )
                                .child(
                                    div()
                                        .id(gpui::SharedString::from(format!("pack-btn-{}", pack.id)))
                                        .cursor_pointer()
                                        .px_2p5()
                                        .py_1()
                                        .rounded(t.small_radius())
                                        .bg(if all_followed {
                                            t.green.opacity(0.16)
                                        } else {
                                            pack_accent
                                        })
                                        .text_xs()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(if all_followed {
                                            t.green
                                        } else {
                                            t.accent_fg
                                        })
                                        .hover(|s| s.opacity(0.88))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if !all_followed {
                                                this.subscribe_starter_pack(pack_id.clone(), cx);
                                            }
                                        }))
                                        .child(if all_followed {
                                            "✓ Followed"
                                        } else {
                                            if remaining == total_in_pack {
                                                "+ Follow Pack"
                                            } else {
                                                "+ Follow Rest"
                                            }
                                        }),
                                ),
                        )
                        .into_any_element(),
                );
            }
            let packs_row = balanced_grid(pack_cards, feed_cols, 12.0);

            newsstand_home = newsstand_home.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2p5()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(t.fg_bright)
                                    .child("✦ CURATED STARTER PACKS"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(t.fg_subtle)
                                    .child("One-click signal bundles across News, AI, Gaming, 3D/VFX, Music & Science"),
                            ),
                    )
                    .child(packs_row),
            );

            // 2. YouTube Creator Spotlight
            let yt_creators: Vec<&CatalogEntry> = self
                .catalog_entries
                .iter()
                .filter(|e| e.source_kind == CatalogSourceKind::YouTube)
                .take(8)
                .collect();
            if !yt_creators.is_empty() {
                let yt_cards: Vec<gpui::AnyElement> = yt_creators
                    .into_iter()
                    .map(|entry| self.render_catalog_card("yt", entry, cx).into_any_element())
                    .collect();
                let yt_grid = balanced_grid(yt_cards, feed_cols, 12.0);
                newsstand_home = newsstand_home.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2p5()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .text_sm()
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(t.fg_bright)
                                        .child("▶ YOUTUBE CREATOR SPOTLIGHT"),
                                )
                                .child(
                                    div()
                                        .id("see-all-yt-creators")
                                        .cursor_pointer()
                                        .text_xs()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(t.accent)
                                        .hover(|s| s.opacity(0.85))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.discover_lens = DiscoverLens::YouTube;
                                            this.discover_scroll.set_offset(point(px(0.0), px(0.0)));
                                            cx.notify();
                                        }))
                                        .child("See all YouTube creators →"),
                                ),
                        )
                        .child(yt_grid),
                );
            }

            // 3. Visual Topic Hubs Grid (Digestible browsing by group, inspired by Newsstand / Feedly clarity)
            let mut hubs_section = div().flex().flex_col().gap_4().w_full();
            for group in CATALOG_GROUPS {
                let mut group_card_items: Vec<gpui::AnyElement> = Vec::new();
                for &cat in group.categories {
                    let count = counts_map.get(cat).copied().unwrap_or(0);
                    if count == 0 {
                        continue;
                    }
                    let featuring: Vec<&str> = self
                        .catalog_entries
                        .iter()
                        .filter(|e| e.category == cat)
                        .take(2)
                        .map(|e| e.title.as_str())
                        .collect();
                    let featuring_text = if featuring.is_empty() {
                        format!("{count} curated sources")
                    } else {
                        format!("Featuring {}", featuring.join(", "))
                    };
                    let hub_accent = category_color(cat, &t);
                    let cat_owned = cat.to_string();
                    let t_h = t.clone();

                    group_card_items.push(
                        div()
                            .id(gpui::SharedString::from(format!("topic-hub-{cat}")))
                            .cursor_pointer()
                            .flex()
                            .flex_col()
                            .gap_1p5()
                            .w_full()
                            .h_full()
                            .p_3()
                            .rounded(t_h.radius())
                            .bg(t_h.bg_dark)
                            .border_1()
                            .border_color(t_h.border_subtle)
                            .hover(|s| s.border_color(hub_accent).bg(t_h.bg_elevated))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.selected_catalog_category = cat_owned.clone();
                                this.discover_scroll.set_offset(point(px(0.0), px(0.0)));
                                this.reload_catalog(cx);
                                this.record_nav_history();
                            }))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(t_h.fg_bright)
                                            .truncate()
                                            .child(cat),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(t_h.fg_subtle)
                                            .child(format!("{count}")),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        category_mark_sized(cat, &t_h, 24.0),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(t_h.fg_muted)
                                            .truncate()
                                            .child(featuring_text),
                                    ),
                            )
                            .into_any_element(),
                    );
                }
                let group_cards = balanced_grid(group_card_items, hub_cols, 10.0);
                hubs_section = hubs_section.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::BOLD)
                                .text_color(t.fg_subtle)
                                .child(group.name.to_uppercase()),
                        )
                        .child(group_cards),
                );
            }
            newsstand_home = newsstand_home.child(hubs_section);
        }

        let mut agent_results_section = div().flex().flex_col().gap_2p5();
        if !self.agent_search_results.is_empty() {
            let result_cards: Vec<gpui::AnyElement> = self
                .agent_search_results
                .iter()
                .map(|entry| self.render_catalog_card("agent", entry, cx).into_any_element())
                .collect();
            let results_grid = balanced_grid(result_cards, feed_cols, 14.0);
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
                                                filtered_entries.len(),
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
                                        let bundle_entries = unsubscribed_entries.clone();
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
                                                        bundle_entries.clone(),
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
                    // Newsstand Lens Strip
                    .child(lens_strip)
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
                    .px(px(layout.discover_pad_x))
                    .py_5()
                    .flex()
                    .flex_col()
                    .gap_5()
                    .when(!self.agent_search_results.is_empty(), |el| {
                        el.child(agent_results_section)
                    })
                    .when(show_newsstand_home, |el| el.child(newsstand_home))
                    .when(!show_newsstand_home && filtered_entries.is_empty(), |el| {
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
                    .when(!show_newsstand_home && !filtered_entries.is_empty(), |el| {
                        el.child(catalog_grid)
                    }),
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

    fn render_catalog_card(
        &self,
        id_prefix: &'static str,
        entry: &CatalogEntry,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = self.theme.clone();
        let norm_url = entry.url.trim_end_matches('/').to_lowercase();
        let alt_norm = youtube_shorts_free_url(&entry.url)
            .map(|u| u.trim_end_matches('/').to_lowercase());
        let is_subbed = self.subscribed_urls.contains(&norm_url)
            || alt_norm
                .as_ref()
                .is_some_and(|a| self.subscribed_urls.contains(a));
        let is_agent = entry.source.starts_with("agent:");
        let is_yt = entry.source_kind == CatalogSourceKind::YouTube;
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
                        "{id_prefix}-card-tag-{}-{tag}",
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
            .id(gpui::SharedString::from(format!(
                "{id_prefix}-cat-card-{}",
                entry.url
            )))
            .flex()
            .flex_col()
            .justify_between()
            .w_full()
            .h_full()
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
                                            .bg(if is_yt {
                                                t.red.opacity(0.20)
                                            } else if is_agent {
                                                t.magenta.opacity(0.2)
                                            } else {
                                                t.accent_soft
                                            })
                                            .text_color(if is_yt {
                                                t.red
                                            } else if is_agent {
                                                t.magenta
                                            } else {
                                                t.accent
                                            })
                                            .text_xs()
                                            .font_weight(FontWeight::BOLD)
                                            .child(if is_yt { "▶".to_string() } else { initial }),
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
                            })
                            .when(!is_agent && entry.featured, |el| {
                                el.child(
                                    div()
                                        .text_xs()
                                        .px_1p5()
                                        .py_0p5()
                                        .rounded(t.small_radius())
                                        .bg(t.yellow.opacity(0.16))
                                        .text_color(t.yellow)
                                        .child("★ Featured"),
                                )
                            })
                            .when(!is_agent && !entry.featured && is_yt, |el| {
                                el.child(
                                    div()
                                        .text_xs()
                                        .px_1p5()
                                        .py_0p5()
                                        .rounded(t.small_radius())
                                        .bg(t.red.opacity(0.16))
                                        .text_color(t.red)
                                        .child("▶ YouTube"),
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
                            .id(gpui::SharedString::from(format!(
                                "{id_prefix}-cat-sub-{}",
                                entry.url
                            )))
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
