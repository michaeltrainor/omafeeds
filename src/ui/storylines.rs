use chrono::Utc;
use gpui::{Context, MouseButton, Window, div, point, prelude::*, px};

use crate::models::NavTarget;
use crate::storylines::{
    DEFAULT_STORYLINES_ARTICLE_LIMIT, Storyline, StorylineStage, run_storylines_update,
};
use crate::theme::OmarchyTheme;
use crate::ui::app::OmafeedsApp;
use crate::ui::layout::LayoutMetrics;

fn stage_colors(stage: StorylineStage, t: &OmarchyTheme) -> (gpui::Hsla, gpui::Hsla) {
    match stage {
        StorylineStage::News => (t.orange, t.orange.opacity(0.16)),
        StorylineStage::Tech => (t.cyan, t.cyan.opacity(0.16)),
        StorylineStage::Essay => (t.magenta, t.magenta.opacity(0.16)),
    }
}

fn format_relative_short(dt: chrono::DateTime<Utc>) -> String {
    let diff = Utc::now().signed_duration_since(dt);
    if diff.num_minutes() < 60 {
        format!("{}m ago", diff.num_minutes().max(1))
    } else if diff.num_hours() < 24 {
        format!("{}h ago", diff.num_hours())
    } else if diff.num_days() < 14 {
        format!("{}d ago", diff.num_days())
    } else {
        dt.format("%b %d").to_string()
    }
}

impl OmafeedsApp {
    pub fn reload_storylines(&mut self, cx: &mut Context<Self>) {
        if let Ok(db) = self.storage.lock() {
            self.storylines = db.list_storylines().unwrap_or_default();
        }
        let still_exists = self
            .selected_storyline_id
            .is_some_and(|id| self.storylines.iter().any(|s| s.id == id));
        if !still_exists {
            self.selected_storyline_id = self.storylines.first().map(|s| s.id);
        }
        cx.notify();
    }

    pub fn open_storyline(&mut self, storyline_id: i64, cx: &mut Context<Self>) {
        self.context_menu = None;
        self.return_to_briefing = false;
        self.return_to_storylines = false;
        self.return_to_research = false;
        self.nav = NavTarget::Storylines;
        self.focus_mode = false;
        self.error_message = None;
        self.selected_storyline_id = Some(storyline_id);
        self.storylines_timeline_scroll
            .set_offset(point(px(0.0), px(0.0)));
        self.record_nav_history();
        cx.notify();
    }

    pub fn select_storyline(&mut self, storyline_id: i64, cx: &mut Context<Self>) {
        self.selected_storyline_id = Some(storyline_id);
        self.storylines_timeline_scroll
            .set_offset(point(px(0.0), px(0.0)));
        cx.notify();
    }

    pub fn toggle_storyline_pin(&mut self, storyline_id: i64, cx: &mut Context<Self>) {
        if let Ok(db) = self.storage.lock()
            && let Ok(pinned) = db.toggle_storyline_pinned(storyline_id)
        {
            self.status_message = Some(if pinned {
                "Pinned storyline to sidebar".into()
            } else {
                "Unpinned storyline".into()
            });
            self.storylines = db.list_storylines().unwrap_or_default();
            cx.notify();
        }
    }

    pub fn delete_storyline(&mut self, storyline_id: i64, cx: &mut Context<Self>) {
        if let Ok(db) = self.storage.lock() {
            let _ = db.delete_storyline(storyline_id);
            self.storylines = db.list_storylines().unwrap_or_default();
        }
        if self.selected_storyline_id == Some(storyline_id) {
            self.selected_storyline_id = self.storylines.first().map(|s| s.id);
        }
        self.status_message = Some("Removed storyline".into());
        cx.notify();
    }

    pub fn set_storylines_window_days(&mut self, days: i64, cx: &mut Context<Self>) {
        self.storylines_window_days = days;
        cx.notify();
    }

    pub fn refresh_storylines(&mut self, cx: &mut Context<Self>) {
        if self.storylines_busy {
            return;
        }
        let settings = self.settings.clone();
        let storage = self.storage.clone();
        let existing = self.storylines.clone();
        let window_days = self.storylines_window_days;
        let muted = self.settings.mute_keywords.clone();

        let articles = if let Ok(db) = self.storage.lock() {
            db.query_articles_for_storylines(window_days, DEFAULT_STORYLINES_ARTICLE_LIMIT)
                .unwrap_or_default()
                .into_iter()
                .filter(|a| !crate::signals::is_article_muted(a, &muted))
                .collect::<Vec<_>>()
        } else {
            Vec::new()
        };

        if articles.is_empty() {
            self.error_message = Some(format!(
                "No articles from the past {window_days} days. Refresh your feeds or pick a wider window."
            ));
            cx.notify();
            return;
        }

        self.storylines_busy = true;
        self.error_message = None;
        self.status_message = Some(format!(
            "Threading Living Storylines ({window_days}d · {} articles) with {}…",
            articles.len(),
            self.active_agent_label()
        ));
        cx.notify();

        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let (agent_id, extraction) =
                        run_storylines_update(&settings, &existing, &articles, window_days)?;
                    let db = storage
                        .lock()
                        .map_err(|_| anyhow::anyhow!("database lock poisoned"))?;
                    let affected = db.apply_storyline_extraction(&extraction, &agent_id)?;
                    Ok::<(String, usize, Option<i64>), anyhow::Error>((
                        agent_id,
                        affected.len(),
                        affected.first().copied(),
                    ))
                })
                .await;

            let _ = this.update(cx, |app, cx| {
                app.storylines_busy = false;
                match result {
                    Ok((agent_id, count, first_id)) => {
                        app.status_message = Some(format!(
                            "Updated {count} Living Storylines via {agent_id}"
                        ));
                        app.error_message = None;
                        if let Some(fid) = first_id {
                            app.selected_storyline_id = Some(fid);
                        }
                        app.reload_storylines(cx);
                    }
                    Err(err) => {
                        app.error_message = Some(format!("Storylines update failed: {err}"));
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    pub fn render_storylines_view(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = self.theme.clone();
        let layout = LayoutMetrics::from_window(window, self.focus_mode);
        let active_agent = self.active_agent_label();

        let visible_storylines: Vec<&Storyline> = self
            .storylines
            .iter()
            .filter(|s| !self.storylines_filter_pinned || s.is_pinned)
            .collect();

        let selected: Option<&Storyline> = self
            .selected_storyline_id
            .and_then(|id| visible_storylines.iter().find(|s| s.id == id).copied())
            .or_else(|| visible_storylines.first().copied());

        let pinned_count = self.storylines.iter().filter(|s| s.is_pinned).count();

        // Top header strip
        let header = div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_3()
            .px_5()
            .py_3()
            .bg(t.bg_dark)
            .border_b_1()
            .border_color(t.border_subtle)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2p5()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .w(px(28.0))
                            .h(px(28.0))
                            .rounded(t.small_radius())
                            .bg(t.accent_soft)
                            .text_color(t.accent)
                            .text_sm()
                            .font_weight(gpui::FontWeight::BOLD)
                            .child("◈"),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_base()
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(t.fg_bright)
                                    .child("Living Storylines"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(t.fg_muted)
                                    .child(format!(
                                        "{} tracked · {} pinned · News → Tech → Essay · via {active_agent}",
                                        self.storylines.len(),
                                        pinned_count
                                    )),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    // Window selector (7d / 14d / 30d)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_0p5()
                            .p_0p5()
                            .rounded(t.small_radius())
                            .bg(t.bg_darker)
                            .border_1()
                            .border_color(t.border_subtle)
                            .children([7_i64, 14, 30].into_iter().map(|days| {
                                let active = self.storylines_window_days == days;
                                let t_w = t.clone();
                                div()
                                    .id(gpui::SharedString::from(format!("storylines-win-{days}")))
                                    .cursor_pointer()
                                    .px_2()
                                    .py_0p5()
                                    .rounded(t_w.small_radius())
                                    .bg(if active {
                                        t_w.accent_soft
                                    } else {
                                        gpui::transparent_black()
                                    })
                                    .text_xs()
                                    .font_weight(if active {
                                        gpui::FontWeight::SEMIBOLD
                                    } else {
                                        gpui::FontWeight::NORMAL
                                    })
                                    .text_color(if active { t_w.accent } else { t_w.fg_muted })
                                    .hover(|s| {
                                        s.bg(if active {
                                            t_w.accent_soft
                                        } else {
                                            t_w.surface_hover
                                        })
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.set_storylines_window_days(days, cx);
                                    }))
                                    .child(format!("{days}d"))
                            })),
                    )
                    // Pinned filter toggle
                    .child(
                        div()
                            .id("storylines-filter-pinned")
                            .cursor_pointer()
                            .px_2p5()
                            .py_1()
                            .rounded(t.small_radius())
                            .border_1()
                            .border_color(if self.storylines_filter_pinned {
                                t.yellow.opacity(0.5)
                            } else {
                                t.border_subtle
                            })
                            .bg(if self.storylines_filter_pinned {
                                t.yellow.opacity(0.16)
                            } else {
                                t.bg_elevated
                            })
                            .text_xs()
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(if self.storylines_filter_pinned {
                                t.yellow
                            } else {
                                t.fg_muted
                            })
                            .hover(|s| s.bg(t.surface_hover))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.storylines_filter_pinned = !this.storylines_filter_pinned;
                                cx.notify();
                            }))
                            .child(if self.storylines_filter_pinned {
                                "★ Pinned Only"
                            } else {
                                "☆ Pinned"
                            }),
                    )
                    // Update / Discover CTA
                    .child(
                        div()
                            .id("storylines-update-btn")
                            .cursor_pointer()
                            .px_3()
                            .py_1()
                            .rounded(t.small_radius())
                            .bg(if self.storylines_busy {
                                t.accent_soft
                            } else {
                                t.accent
                            })
                            .text_xs()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(if self.storylines_busy {
                                t.accent
                            } else {
                                t.accent_fg
                            })
                            .hover(|s| s.opacity(0.9))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.refresh_storylines(cx);
                            }))
                            .child(if self.storylines_busy {
                                "◌ Threading Storylines…"
                            } else {
                                "✦ Update Storylines"
                            }),
                    ),
            );

        // Main body: empty state or split rail + timeline
        let body = if visible_storylines.is_empty() {
            div()
                .flex_1()
                .h_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_3()
                .p_8()
                .child(div().text_2xl().text_color(t.accent).child("◈"))
                .child(
                    div()
                        .text_xl()
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(t.fg_bright)
                        .child(if self.storylines_filter_pinned {
                            "No Pinned Storylines Yet"
                        } else {
                            "Track Living Storylines Across Days & Weeks"
                        }),
                )
                .child(
                    div()
                        .max_w(px(500.0))
                        .text_sm()
                        .text_color(t.fg_muted)
                        .child(if self.storylines_filter_pinned {
                            "Pin any storyline to keep it handy in your sidebar and filter view."
                        } else {
                            "Instead of isolated daily snapshots, Living Storylines threads evolving narratives across your feeds — from breaking News to Technical deep-dives to long-form Essays — and summarizes what changed since last week."
                        }),
                )
                .child(
                    div()
                        .id("storylines-empty-cta")
                        .cursor_pointer()
                        .mt_2()
                        .px_4()
                        .py_2()
                        .rounded(t.small_radius())
                        .bg(t.accent)
                        .text_sm()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(t.accent_fg)
                        .hover(|s| s.opacity(0.9))
                        .on_click(cx.listener(|this, _, _, cx| {
                            if this.storylines_filter_pinned {
                                this.storylines_filter_pinned = false;
                                cx.notify();
                            } else {
                                this.refresh_storylines(cx);
                            }
                        }))
                        .child(if self.storylines_filter_pinned {
                            "Show All Storylines"
                        } else if self.storylines_busy {
                            "◌ Threading Storylines…"
                        } else {
                            "✦ Discover Storylines"
                        }),
                )
                .into_any_element()
        } else {
            // Left rail: storyline index
            let mut list_col = div().flex().flex_col().gap_1p5();
            for s in &visible_storylines {
                let sid = s.id;
                let is_active = selected.is_some_and(|sel| sel.id == sid);
                let (n_news, n_tech, n_essay) = s.stage_counts();
                let t_row = t.clone();

                list_col = list_col.child(
                    div()
                        .id(("storyline-rail-item", sid as usize))
                        .cursor_pointer()
                        .p_3()
                        .rounded(t_row.radius())
                        .bg(if is_active {
                            t_row.accent_soft
                        } else {
                            t_row.bg_dark
                        })
                        .border_1()
                        .border_color(if is_active {
                            t_row.accent.opacity(0.55)
                        } else {
                            t_row.border_subtle
                        })
                        .hover(|st| {
                            st.bg(if is_active {
                                t_row.accent_soft
                            } else {
                                t_row.surface_hover
                            })
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.select_storyline(sid, cx);
                        }))
                        .flex()
                        .flex_col()
                        .gap_1p5()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w(px(0.0))
                                        .text_sm()
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(if is_active {
                                            t_row.fg_bright
                                        } else {
                                            t_row.fg
                                        })
                                        .truncate()
                                        .child(if s.is_pinned {
                                            format!("★ {}", s.title)
                                        } else {
                                            s.title.clone()
                                        }),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .px_1p5()
                                        .py_0p5()
                                        .rounded(t_row.small_radius())
                                        .bg(t_row.bg_elevated)
                                        .text_color(t_row.fg_muted)
                                        .child(format!("{}", s.articles.len())),
                                ),
                        )
                        .when(!s.delta_summary.is_empty(), |el| {
                            el.child(
                                div()
                                    .text_xs()
                                    .text_color(t_row.fg_muted)
                                    .line_clamp(2)
                                    .child(s.delta_summary.clone()),
                            )
                        })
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
                                        .gap_1()
                                        .when(n_news > 0, |el| {
                                            el.child(
                                                div()
                                                    .text_xs()
                                                    .px_1p5()
                                                    .rounded(t_row.small_radius())
                                                    .bg(t_row.orange.opacity(0.16))
                                                    .text_color(t_row.orange)
                                                    .child(format!("{n_news}N")),
                                            )
                                        })
                                        .when(n_tech > 0, |el| {
                                            el.child(
                                                div()
                                                    .text_xs()
                                                    .px_1p5()
                                                    .rounded(t_row.small_radius())
                                                    .bg(t_row.cyan.opacity(0.16))
                                                    .text_color(t_row.cyan)
                                                    .child(format!("{n_tech}T")),
                                            )
                                        })
                                        .when(n_essay > 0, |el| {
                                            el.child(
                                                div()
                                                    .text_xs()
                                                    .px_1p5()
                                                    .rounded(t_row.small_radius())
                                                    .bg(t_row.magenta.opacity(0.16))
                                                    .text_color(t_row.magenta)
                                                    .child(format!("{n_essay}E")),
                                            )
                                        }),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(t_row.fg_subtle)
                                        .child(format_relative_short(s.last_updated_at)),
                                ),
                        ),
                );
            }

            let left_rail = div()
                .id("storylines-rail-scroll")
                .w(px(layout.storylines_rail_width))
                .flex_shrink_0()
                .h_full()
                .overflow_y_scroll()
                .track_scroll(&self.storylines_list_scroll)
                .p_3()
                .bg(t.bg_darker)
                .border_r_1()
                .border_color(t.border_subtle)
                .child(list_col);

            let right_pane = if let Some(storyline) = selected {
                self.render_storyline_timeline(storyline, &layout, cx)
                    .into_any_element()
            } else {
                div().flex_1().into_any_element()
            };

            div()
                .flex()
                .flex_row()
                .flex_1()
                .min_h(px(0.0))
                .w_full()
                .child(left_rail)
                .child(right_pane)
                .into_any_element()
        };

        div()
            .id("storylines-view-root")
            .flex()
            .flex_col()
            .flex_1()
            .h_full()
            .min_w(px(0.0))
            .bg(t.bg)
            .child(header)
            .child(body)
    }

    fn render_storyline_timeline(
        &self,
        storyline: &Storyline,
        layout: &LayoutMetrics,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = self.theme.clone();
        let split_layout = layout.storylines_split_layout();
        let sid = storyline.id;
        let is_pinned = storyline.is_pinned;
        let (n_news, n_tech, n_essay) = storyline.stage_counts();

        // Build vertical evolution timeline nodes
        let total = storyline.articles.len();
        let mut timeline_nodes = div().flex().flex_col();
        for (idx, item) in storyline.articles.iter().enumerate() {
            let is_last = idx + 1 == total;
            let (stage_fg, stage_bg) = stage_colors(item.stage, &t);
            let article_id = item.article_id;
            let article_url = item.url.clone();
            let t_node = t.clone();

            timeline_nodes = timeline_nodes.child(
                div()
                    .flex()
                    .flex_row()
                    .gap_3p5()
                    .w_full()
                    // Left spine column: date + dot + vertical connector line
                    .child(
                        div()
                            .w(px(74.0))
                            .flex_shrink_0()
                            .flex()
                            .flex_col()
                            .items_end()
                            .pt_2()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t_node.fg_muted)
                                    .child(item.published_at.format("%b %d").to_string()),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(t_node.fg_subtle)
                                    .child(item.published_at.format("%Y").to_string()),
                            ),
                    )
                    .child(
                        div()
                            .w(px(18.0))
                            .flex_shrink_0()
                            .flex()
                            .flex_col()
                            .items_center()
                            .child(
                                div()
                                    .mt_2p5()
                                    .w(px(10.0))
                                    .h(px(10.0))
                                    .rounded(px(999.0))
                                    .bg(stage_fg)
                                    .border_2()
                                    .border_color(t_node.bg),
                            )
                            .when(!is_last, |el| {
                                el.child(
                                    div()
                                        .w(px(2.0))
                                        .flex_1()
                                        .min_h(px(24.0))
                                        .bg(t_node.border_subtle),
                                )
                            }),
                    )
                    // Right clickable article card
                    .child(
                        div()
                            .id(("storyline-node", article_id as usize))
                            .flex_1()
                            .min_w(px(0.0))
                            .mb_3()
                            .p_3p5()
                            .cursor_pointer()
                            .rounded(t_node.radius())
                            .bg(t_node.bg_dark)
                            .border_1()
                            .border_color(t_node.border_subtle)
                            .hover(|s| s.bg(t_node.surface_hover).border_color(t_node.border))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.open_article_in_reader(article_id, cx);
                            }))
                            .on_mouse_down(
                                MouseButton::Middle,
                                cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.middle_click_open_article(article_id, &article_url, cx);
                                }),
                            )
                            .flex()
                            .flex_col()
                            .gap_1p5()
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
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                                    .px_2()
                                                    .py_0p5()
                                                    .rounded(t_node.small_radius())
                                                    .bg(stage_bg)
                                                    .text_color(stage_fg)
                                                    .child(item.stage.label()),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .font_weight(gpui::FontWeight::MEDIUM)
                                                    .text_color(t_node.fg_muted)
                                                    .child(item.feed_title.clone()),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .id(("storyline-peek", article_id as usize))
                                                    .cursor_pointer()
                                                    .px_1p5()
                                                    .py_0p5()
                                                    .rounded(t_node.small_radius())
                                                    .bg(t_node.bg_elevated)
                                                    .text_xs()
                                                    .text_color(t_node.fg_muted)
                                                    .hover(|s| {
                                                        s.bg(t_node.accent_soft)
                                                            .text_color(t_node.accent)
                                                    })
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        cx.stop_propagation();
                                                        this.open_quick_peek(article_id, cx);
                                                    }))
                                                    .child("Peek"),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(if item.is_read {
                                                        t_node.fg_subtle
                                                    } else {
                                                        t_node.accent
                                                    })
                                                    .child(if item.is_read {
                                                        "Read"
                                                    } else {
                                                        "● Unread"
                                                    }),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(if item.is_read {
                                        t_node.fg
                                    } else {
                                        t_node.fg_bright
                                    })
                                    .child(item.title.clone()),
                            )
                            .when(!item.milestone_note.is_empty(), |el| {
                                el.child(
                                    div()
                                        .text_xs()
                                        .line_height(px(18.0))
                                        .text_color(t_node.fg_muted)
                                        .child(item.milestone_note.clone()),
                                )
                            }),
                    ),
            );
        }

        let header_card = div()
            .flex()
            .items_start()
            .justify_between()
            .gap_4()
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.accent)
                            .child(format!(
                                "LIVING STORYLINE · {} · {} ARTICLES",
                                storyline.span_label().to_uppercase(),
                                storyline.articles.len()
                            )),
                    )
                    .child(
                        div()
                            .text_2xl()
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(t.fg_bright)
                            .child(storyline.title.clone()),
                    )
                    .when(!storyline.topic_summary.is_empty(), |el| {
                        el.child(
                            div()
                                .text_sm()
                                .line_height(px(21.0))
                                .text_color(t.fg_muted)
                                .child(storyline.topic_summary.clone()),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .flex_shrink_0()
                    .child(
                        div()
                            .id("storyline-pin-btn")
                            .cursor_pointer()
                            .px_2p5()
                            .py_1()
                            .rounded(t.small_radius())
                            .border_1()
                            .border_color(if is_pinned {
                                t.yellow.opacity(0.5)
                            } else {
                                t.border_subtle
                            })
                            .bg(if is_pinned {
                                t.yellow.opacity(0.16)
                            } else {
                                t.bg_elevated
                            })
                            .text_xs()
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(if is_pinned { t.yellow } else { t.fg })
                            .hover(|s| s.bg(t.surface_hover))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.toggle_storyline_pin(sid, cx);
                            }))
                            .child(if is_pinned { "★ Pinned" } else { "☆ Pin" }),
                    )
                    .child(
                        div()
                            .id("storyline-delete-btn")
                            .cursor_pointer()
                            .px_2()
                            .py_1()
                            .rounded(t.small_radius())
                            .bg(t.bg_elevated)
                            .text_xs()
                            .text_color(t.fg_muted)
                            .hover(|s| s.bg(t.red.opacity(0.16)).text_color(t.red))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.delete_storyline(sid, cx);
                            }))
                            .child("×"),
                    ),
            );

        let side_brief = div()
            .flex()
            .flex_col()
            .gap_4()
            .when(split_layout, |el| el.w(px(360.0)).flex_shrink_0())
            .when(!split_layout, |el| el.w_full())
            // "What changed since last week" Delta Callout Card
            .when(!storyline.delta_summary.is_empty(), |el| {
                el.child(
                    div()
                        .p_4()
                        .rounded(t.radius())
                        .bg(t.accent_soft)
                        .border_1()
                        .border_color(t.accent.opacity(0.35))
                        .border_l_4()
                        .flex()
                        .flex_col()
                        .gap_1p5()
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .justify_between()
                                .gap_1()
                                .child(
                                    div()
                                        .text_xs()
                                        .font_weight(gpui::FontWeight::BOLD)
                                        .text_color(t.accent)
                                        .child(match self.storylines_window_days {
                                            7 => "✦ WHAT CHANGED OVER THE PAST 7 DAYS",
                                            30 => "✦ WHAT CHANGED OVER THE PAST 30 DAYS",
                                            _ => "✦ WHAT CHANGED OVER THE PAST 14 DAYS",
                                        }),
                                )
                                .when(!storyline.agent_name.is_empty(), |d| {
                                    d.child(
                                        div()
                                            .text_xs()
                                            .text_color(t.fg_muted)
                                            .child(format!(
                                                "via {} · {}",
                                                storyline.agent_name,
                                                format_relative_short(storyline.last_updated_at)
                                            )),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .text_sm()
                                .line_height(px(22.0))
                                .text_color(t.fg_bright)
                                .child(storyline.delta_summary.clone()),
                        ),
                )
            })
            // Stage evolution summary strip
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .px_3()
                    .py_2p5()
                    .rounded(t.small_radius())
                    .bg(t.bg_dark)
                    .border_1()
                    .border_color(t.border_subtle)
                    .child(
                        div()
                            .text_xs()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.fg_subtle)
                            .child("ARC:"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .px_2()
                            .py_0p5()
                            .rounded(t.small_radius())
                            .bg(t.orange.opacity(0.16))
                            .text_color(t.orange)
                            .child(format!("News ({n_news})")),
                    )
                    .child(div().text_xs().text_color(t.fg_subtle).child("→"))
                    .child(
                        div()
                            .text_xs()
                            .px_2()
                            .py_0p5()
                            .rounded(t.small_radius())
                            .bg(t.cyan.opacity(0.16))
                            .text_color(t.cyan)
                            .child(format!("Tech ({n_tech})")),
                    )
                    .child(div().text_xs().text_color(t.fg_subtle).child("→"))
                    .child(
                        div()
                            .text_xs()
                            .px_2()
                            .py_0p5()
                            .rounded(t.small_radius())
                            .bg(t.magenta.opacity(0.16))
                            .text_color(t.magenta)
                            .child(format!("Essay ({n_essay})")),
                    ),
            );

        let timeline_section = div()
            .flex()
            .flex_col()
            .gap_2()
            .flex_1()
            .min_w(px(0.0))
            .child(
                div()
                    .text_xs()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(t.fg_subtle)
                    .child("CHRONOLOGICAL EVOLUTION (CLICK ANY ARTICLE TO READ)"),
            )
            .child(timeline_nodes);

        let main_body = if split_layout {
            div()
                .w_full()
                .flex()
                .flex_row()
                .items_start()
                .gap_6()
                .child(timeline_section)
                .child(side_brief)
        } else {
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap_5()
                .child(side_brief)
                .child(timeline_section)
        };

        div()
            .id("storylines-timeline-scroll")
            .flex_1()
            .min_w(px(0.0))
            .h_full()
            .overflow_y_scroll()
            .track_scroll(&self.storylines_timeline_scroll)
            .px_6()
            .py_6()
            .flex()
            .flex_col()
            .items_center()
            .child(
                div()
                    .w_full()
                    .max_w(px(layout.storylines_max_width))
                    .flex()
                    .flex_col()
                    .gap_5()
                    .child(header_card)
                    .child(main_body),
            )
    }
}
