use gpui::{Context, MouseButton, MouseDownEvent, ObjectFit, Window, div, img, point, prelude::*, px};

use crate::feeds::parse_content_blocks;
use crate::models::{
    AiActionKind, BriefScope, BriefStory, BriefWindow, ContentBlock, DailyBriefEdition, NavTarget,
    PresentationMode, VideoProvider, truncate_clean,
};
use crate::readability::is_likely_truncated_teaser;
use crate::signals::{filter_daily_brief_edition, matched_watchlist_topics};
use crate::ui::app::OmafeedsApp;

impl OmafeedsApp {
    pub fn render_article_reader_pane(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = self.theme.clone();
        let Some(article) = self.selected_article().cloned() else {
            return div()
                .flex_1()
                .h_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_3()
                .p_8()
                .bg(t.bg)
                .child(div().text_2xl().text_color(t.fg_subtle).child("◉"))
                .child(
                    div()
                        .text_base()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(t.fg_bright)
                        .child("Select an article to read"),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(t.fg_muted)
                        .child("J / K navigate · M read · S star · F full article · Z focus · I AI summary · ? shortcuts"),
                )
                .when(self.focus_mode, |el| {
                    el.child(
                        div()
                            .id("reader-empty-exit-focus")
                            .cursor_pointer()
                            .mt_2()
                            .px_3()
                            .py_1p5()
                            .rounded(t.small_radius())
                            .bg(t.accent_soft)
                            .border_1()
                            .border_color(t.accent)
                            .text_xs()
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(t.accent)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.toggle_focus_mode(cx);
                            }))
                            .child("✕ Exit Focus Mode (Z)"),
                    )
                })
                .into_any_element();
        };

        let id = article.id;
        let feed_id = article.feed_id;
        let feed_category = article.feed_category.clone();
        let url = article.url.clone();
        let url_for_err = url.clone();
        let url_for_title_mid = url.clone();
        let article_for_ctx = article.clone();
        let has_full = article.has_full_content();
        let is_fetching_full = self.full_fetch_busy.contains(&id);
        let full_fetch_err = self.full_fetch_errors.get(&id).cloned();
        let viewing_full = has_full && !self.show_rss_fallback_ids.contains(&id);
        let show_teaser_hint = !has_full
            && !is_fetching_full
            && full_fetch_err.is_none()
            && is_likely_truncated_teaser(&article);

        let (active_html, active_text) = if viewing_full {
            (
                article.effective_content_html(),
                article.effective_content_text(),
            )
        } else {
            (article.content_html.as_str(), article.content_text.as_str())
        };
        let blocks = parse_content_blocks(active_html, active_text, Some(&article.url));
        let active_hero_url = if viewing_full {
            article.effective_image_url()
        } else {
            article.image_url.as_deref()
        };
        let has_matching_lead_video = blocks.first().is_some_and(|b| {
            matches!(
                b,
                ContentBlock::Video {
                    thumbnail_url: Some(thumb),
                    ..
                } if active_hero_url == Some(thumb.as_str())
            )
        });
        let hero_path = if self.settings.show_thumbnails && !has_matching_lead_video {
            active_hero_url
                .and_then(|u| self.image_paths.get(u))
                .and_then(|p| p.clone())
        } else {
            None
        };

        let active_agent = self.active_agent_label();
        let body_size = px(self.settings.reader_font_size);
        let body_leading = px(self.settings.reader_font_size * 1.65);

        let mut content_col = div().flex().flex_col().gap_3p5();
        let mut video_idx = 0usize;
        for block in blocks {
            match block {
                ContentBlock::Heading { level, text } => {
                    let size = match level {
                        1 => px(self.settings.reader_font_size + 7.0),
                        2 => px(self.settings.reader_font_size + 4.0),
                        _ => px(self.settings.reader_font_size + 2.0),
                    };
                    content_col = content_col.child(
                        div()
                            .pt_2()
                            .text_size(size)
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(t.fg_bright)
                            .child(text),
                    );
                }
                ContentBlock::Paragraph(text) => {
                    content_col = content_col.child(
                        div()
                            .text_size(body_size)
                            .line_height(body_leading)
                            .text_color(t.fg)
                            .child(text),
                    );
                }
                ContentBlock::Quote(text) => {
                    content_col = content_col.child(
                        div()
                            .pl_4()
                            .py_2()
                            .border_l_2()
                            .border_color(t.accent)
                            .bg(t.bg_dark)
                            .rounded(t.small_radius())
                            .text_size(body_size)
                            .line_height(body_leading)
                            .text_color(t.fg_muted)
                            .child(text),
                    );
                }
                ContentBlock::Code(text) => {
                    content_col = content_col.child(
                        div()
                            .p_3p5()
                            .rounded(t.small_radius())
                            .bg(t.bg_darker)
                            .border_1()
                            .border_color(t.border_subtle)
                            .font_family(t.mono_font.clone())
                            .text_xs()
                            .line_height(px(18.0))
                            .text_color(t.cyan)
                            .child(text),
                    );
                }
                ContentBlock::ListItem(text) => {
                    content_col = content_col.child(
                        div()
                            .flex()
                            .gap_2()
                            .pl_2()
                            .text_size(body_size)
                            .line_height(body_leading)
                            .text_color(t.fg)
                            .child(div().text_color(t.accent).child("•"))
                            .child(div().flex_1().child(text)),
                    );
                }
                ContentBlock::Image { url: img_url, alt } => {
                    if let Some(Some(local)) = self.image_paths.get(&img_url)
                        && Some(img_url.as_str()) != active_hero_url
                    {
                        content_col = content_col.child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    div()
                                        .w_full()
                                        .max_h(px(360.0))
                                        .rounded(t.small_radius())
                                        .overflow_hidden()
                                        .child(
                                            img(local.clone())
                                                .w_full()
                                                .max_h(px(360.0))
                                                .object_fit(ObjectFit::Contain),
                                        ),
                                )
                                .when(!alt.is_empty(), |d| {
                                    d.child(div().text_xs().text_color(t.fg_subtle).child(alt))
                                }),
                        );
                    }
                }
                ContentBlock::Video {
                    url: vid_url,
                    thumbnail_url,
                    title: vid_title,
                    provider,
                } => {
                    let card_title = vid_title.or_else(|| Some(article.title.clone()));
                    content_col = content_col.child(self.render_video_card(
                        video_idx,
                        vid_url,
                        thumbnail_url,
                        card_title,
                        provider,
                        cx,
                    ));
                    video_idx += 1;
                }
            }
        }

        // Ephemeral AI result (Critique / Ask) only shown for the matching article.
        let show_ephemeral = self.ai_ephemeral_article_id == Some(id)
            && self.ai_ephemeral_output.is_some();

        let article_pos = self.articles.iter().position(|a| a.id == id);
        let prev_article_id = article_pos
            .filter(|&i| i > 0)
            .and_then(|i| self.articles.get(i - 1))
            .map(|a| a.id);
        let next_article_id = article_pos
            .and_then(|i| self.articles.get(i + 1))
            .map(|a| a.id);
        let total_articles = self.articles.len();

        div()
            .id("reader-pane-root")
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(340.0))
            .h_full()
            .bg(t.bg)
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    this.open_article_context_menu(ev.position, &article_for_ctx, true, cx);
                }),
            )
            // Reader top action strip
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .px_4()
                    .py_2()
                    .bg(t.bg_dark)
                    .border_b_1()
                    .border_color(t.border_subtle)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .when(self.return_to_briefing, |el| {
                                el.child(
                                    div()
                                        .id("reader-back-to-brief")
                                        .cursor_pointer()
                                        .px_2p5()
                                        .py_1()
                                        .rounded(t.small_radius())
                                        .bg(t.accent_soft)
                                        .border_1()
                                        .border_color(t.accent.opacity(0.4))
                                        .text_xs()
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(t.accent)
                                        .hover(|s| s.opacity(0.88))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.select_nav(NavTarget::AiBriefing, cx);
                                        }))
                                        .child("← Daily Brief"),
                                )
                            })
                            .when(self.return_to_storylines, |el| {
                                el.child(
                                    div()
                                        .id("reader-back-to-storylines")
                                        .cursor_pointer()
                                        .px_2p5()
                                        .py_1()
                                        .rounded(t.small_radius())
                                        .bg(t.accent_soft)
                                        .border_1()
                                        .border_color(t.accent.opacity(0.4))
                                        .text_xs()
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(t.accent)
                                        .hover(|s| s.opacity(0.88))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.select_nav(NavTarget::Storylines, cx);
                                        }))
                                        .child("← Storylines"),
                                )
                            })
                            .child(
                                div()
                                    .id("reader-toggle-read")
                                    .cursor_pointer()
                                    .px_2p5()
                                    .py_1()
                                    .rounded(t.small_radius())
                                    .bg(t.bg_elevated)
                                    .text_xs()
                                    .text_color(t.fg)
                                    .hover(|s| s.bg(t.surface_hover))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.toggle_read_for(id, cx);
                                    }))
                                    .child(if article.is_read {
                                        "○ Unread"
                                    } else {
                                        "● Read"
                                    }),
                            )
                            .child(
                                div()
                                    .id("reader-toggle-star")
                                    .cursor_pointer()
                                    .px_2p5()
                                    .py_1()
                                    .rounded(t.small_radius())
                                    .bg(if article.is_starred {
                                        t.yellow.opacity(0.18)
                                    } else {
                                        t.bg_elevated
                                    })
                                    .text_xs()
                                    .text_color(if article.is_starred { t.yellow } else { t.fg })
                                    .hover(|s| s.bg(t.surface_hover))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.toggle_star_for(id, cx);
                                    }))
                                    .child(if article.is_starred {
                                        "★ Starred"
                                    } else {
                                        "☆ Star"
                                    }),
                            )
                            .child(
                                div()
                                    .id("reader-toggle-later")
                                    .cursor_pointer()
                                    .px_2p5()
                                    .py_1()
                                    .rounded(t.small_radius())
                                    .bg(if article.is_read_later {
                                        t.accent_soft
                                    } else {
                                        t.bg_elevated
                                    })
                                    .text_xs()
                                    .text_color(if article.is_read_later {
                                        t.accent
                                    } else {
                                        t.fg
                                    })
                                    .hover(|s| s.bg(t.surface_hover))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.toggle_read_later_for(id, cx);
                                    }))
                                    .child(if article.is_read_later {
                                        "⚑ Saved"
                                    } else {
                                        "⚑ Later"
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .when(self.focus_mode, |el| {
                                let pos_label = article_pos
                                    .map(|i| format!("{} / {}", i + 1, total_articles))
                                    .unwrap_or_default();
                                el.child(
                                    div()
                                        .id("reader-focus-hist-back")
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
                                        .id("reader-focus-hist-fwd")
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
                                        .id("reader-focus-prev")
                                        .cursor_pointer()
                                        .px_2()
                                        .py_1()
                                        .rounded(t.small_radius())
                                        .bg(t.bg_elevated)
                                        .text_xs()
                                        .text_color(if prev_article_id.is_some() {
                                            t.fg
                                        } else {
                                            t.fg_subtle
                                        })
                                        .hover(|s| s.bg(t.surface_hover))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if let Some(pid) = prev_article_id {
                                                this.select_article(pid, cx);
                                            }
                                        }))
                                        .child("← Prev"),
                                )
                                .when(!pos_label.is_empty(), |d| {
                                    d.child(
                                        div()
                                            .px_1()
                                            .text_xs()
                                            .text_color(t.fg_muted)
                                            .child(pos_label),
                                    )
                                })
                                .child(
                                    div()
                                        .id("reader-focus-next")
                                        .cursor_pointer()
                                        .px_2()
                                        .py_1()
                                        .rounded(t.small_radius())
                                        .bg(t.bg_elevated)
                                        .text_xs()
                                        .text_color(if next_article_id.is_some() {
                                            t.fg
                                        } else {
                                            t.fg_subtle
                                        })
                                        .hover(|s| s.bg(t.surface_hover))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if let Some(nid) = next_article_id {
                                                this.select_article(nid, cx);
                                            }
                                        }))
                                        .child("Next →"),
                                )
                            })
                            .child(
                                div()
                                    .id("reader-focus-toggle")
                                    .cursor_pointer()
                                    .px_2p5()
                                    .py_1()
                                    .rounded(t.small_radius())
                                    .border_1()
                                    .border_color(if self.focus_mode {
                                        t.accent
                                    } else {
                                        t.border_subtle
                                    })
                                    .bg(if self.focus_mode {
                                        t.accent_soft
                                    } else {
                                        t.bg_elevated
                                    })
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(if self.focus_mode { t.accent } else { t.fg })
                                    .hover(|s| s.bg(t.surface_hover))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.toggle_focus_mode(cx);
                                    }))
                                    .child(if self.focus_mode {
                                        "✕ Exit Focus (Z)"
                                    } else {
                                        "⤢ Focus"
                                    }),
                            )
                            .child(
                                div()
                                    .id("reader-fetch-full")
                                    .cursor_pointer()
                                    .px_2p5()
                                    .py_1()
                                    .rounded(t.small_radius())
                                    .bg(if is_fetching_full {
                                        t.accent_soft
                                    } else if viewing_full {
                                        t.green.opacity(0.16)
                                    } else {
                                        t.bg_elevated
                                    })
                                    .border_1()
                                    .border_color(if is_fetching_full {
                                        t.accent.opacity(0.4)
                                    } else if viewing_full {
                                        t.green.opacity(0.4)
                                    } else {
                                        t.border_subtle
                                    })
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(if is_fetching_full {
                                        t.accent
                                    } else if viewing_full {
                                        t.green
                                    } else {
                                        t.fg
                                    })
                                    .hover(|s| s.bg(t.surface_hover).text_color(t.fg_bright))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.fetch_full_article_for(id, false, cx);
                                    }))
                                    .child(if is_fetching_full {
                                        "◌ Fetching…"
                                    } else if viewing_full {
                                        "✓ Full Article"
                                    } else if has_full {
                                        "▤ Show Full"
                                    } else {
                                        "▤ Full Article"
                                    }),
                            )
                            .child(
                                div()
                                    .id("reader-open-browser")
                                    .cursor_pointer()
                                    .px_2p5()
                                    .py_1()
                                    .rounded(t.small_radius())
                                    .bg(t.accent)
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(t.accent_fg)
                                    .hover(|s| s.opacity(0.9))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.open_article_in_browser(&url, cx);
                                    }))
                                    .child("Open Original ↗"),
                            )
                            .when(self.view_mode == PresentationMode::Cards, |el| {
                                el.child(
                                    div()
                                        .id("reader-close-drawer")
                                        .cursor_pointer()
                                        .px_2()
                                        .py_1()
                                        .rounded(t.small_radius())
                                        .bg(t.bg_elevated)
                                        .text_xs()
                                        .text_color(t.fg_muted)
                                        .hover(|s| s.bg(t.surface_hover).text_color(t.fg_bright))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.selected_article_id = None;
                                            cx.notify();
                                        }))
                                        .child("✕"),
                                )
                            }),
                    ),
            )
            // Inline Omarchy AI Workflow Bar
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .px_4()
                    .py_2()
                    .bg(t.bg_darker)
                    .border_b_1()
                    .border_color(t.border_subtle)
                    .child(
                        div()
                            .text_xs()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.magenta)
                            .child(format!("✦ {active_agent}")),
                    )
                    .child(
                        div()
                            .id("ai-summarize-btn")
                            .cursor_pointer()
                            .px_2p5()
                            .py_1()
                            .rounded(t.small_radius())
                            .bg(t.accent_soft)
                            .text_xs()
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(t.accent)
                            .hover(|s| s.opacity(0.85))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.run_ai_on_selected(AiActionKind::Summarize, cx);
                            }))
                            .child("Summarize"),
                    )
                    .child(
                        div()
                            .id("ai-takeaways-btn")
                            .cursor_pointer()
                            .px_2p5()
                            .py_1()
                            .rounded(t.small_radius())
                            .bg(t.bg_elevated)
                            .border_1()
                            .border_color(t.border_subtle)
                            .text_xs()
                            .text_color(t.fg)
                            .hover(|s| s.bg(t.surface_hover).text_color(t.fg_bright))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.run_ai_on_selected(AiActionKind::KeyTakeaways, cx);
                            }))
                            .child("Takeaways"),
                    )
                    .child(
                        div()
                            .id("ai-critique-btn")
                            .cursor_pointer()
                            .px_2p5()
                            .py_1()
                            .rounded(t.small_radius())
                            .bg(t.bg_elevated)
                            .border_1()
                            .border_color(t.border_subtle)
                            .text_xs()
                            .text_color(t.fg)
                            .hover(|s| s.bg(t.surface_hover).text_color(t.fg_bright))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.run_ai_on_selected(AiActionKind::ExplainAndCritique, cx);
                            }))
                            .child("Analyze"),
                    )
                    .child(
                        div()
                            .id("reader-research-btn")
                            .cursor_pointer()
                            .px_2p5()
                            .py_1()
                            .rounded(t.small_radius())
                            .bg(t.bg_elevated)
                            .border_1()
                            .border_color(t.border_subtle)
                            .text_xs()
                            .text_color(t.fg)
                            .hover(|s| s.bg(t.surface_hover).text_color(t.fg_bright))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.send_article_to_research(id, cx);
                            }))
                            .child("Research"),
                    )
                    .child(div().flex_1().min_w(px(180.0)).child(self.ai_ask_input.clone()))
                    .child(
                        div()
                            .id("ai-ask-submit")
                            .cursor_pointer()
                            .px_2p5()
                            .py_1()
                            .rounded(t.small_radius())
                            .bg(t.magenta.opacity(0.2))
                            .text_xs()
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(t.magenta)
                            .hover(|s| s.opacity(0.85))
                            .on_click(cx.listener(|this, _, window, cx| {
                                let q = this.ai_ask_input.read(cx).text().trim().to_string();
                                if !q.is_empty() {
                                    this.run_ai_on_selected(AiActionKind::Ask(q), cx);
                                    this.ai_ask_input.update(cx, |i, cx| i.clear(window, cx));
                                }
                            }))
                            .child("Ask"),
                    ),
            )
            // Scrollable editorial body
            .child(
                div()
                    .id("reader-body-scroll")
                    .flex_1()
                    .overflow_y_scroll()
                    .track_scroll(&self.reader_scroll)
                    .px_8()
                    .py_6()
                    .flex()
                    .flex_col()
                    .items_center()
                    .child(
                        div()
                            .w_full()
                            .max_w(px(self.settings.reader_max_width))
                            .flex()
                            .flex_col()
                            .gap_4()
                            // Busy AI banner
                            .when_some(self.ai_busy.clone(), |el, msg| {
                                el.child(
                                    div()
                                        .px_3p5()
                                        .py_2p5()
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
                            // Full-article loading banner
                            .when(is_fetching_full, |el| {
                                el.child(
                                    div()
                                        .px_3p5()
                                        .py_2p5()
                                        .rounded(t.small_radius())
                                        .bg(t.accent_soft)
                                        .border_1()
                                        .border_color(t.accent.opacity(0.4))
                                        .text_xs()
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .text_color(t.accent)
                                        .child("◌ Fetching and extracting full article…"),
                                )
                            })
                            // Full-article error banner
                            .when_some(full_fetch_err, |el, err_msg| {
                                el.child(
                                    div()
                                        .p_3()
                                        .rounded(t.small_radius())
                                        .bg(t.red.opacity(0.12))
                                        .border_1()
                                        .border_color(t.red.opacity(0.45))
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap_3()
                                        .child(
                                            div()
                                                .flex_1()
                                                .text_xs()
                                                .text_color(t.red)
                                                .child(format!("Could not load full article: {err_msg}")),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap_1p5()
                                                .child(
                                                    div()
                                                        .id("reader-retry-full")
                                                        .cursor_pointer()
                                                        .px_2()
                                                        .py_0p5()
                                                        .rounded(t.small_radius())
                                                        .bg(t.bg_elevated)
                                                        .text_xs()
                                                        .text_color(t.fg_bright)
                                                        .hover(|s| s.bg(t.surface_hover))
                                                        .on_click(cx.listener(move |this, _, _, cx| {
                                                            this.fetch_full_article_for(id, true, cx);
                                                        }))
                                                        .child("Retry"),
                                                )
                                                .child(
                                                    div()
                                                        .id("reader-err-open")
                                                        .cursor_pointer()
                                                        .px_2()
                                                        .py_0p5()
                                                        .rounded(t.small_radius())
                                                        .bg(t.bg_elevated)
                                                        .text_xs()
                                                        .text_color(t.fg)
                                                        .hover(|s| s.bg(t.surface_hover))
                                                        .on_click(cx.listener(move |this, _, _, cx| {
                                                            this.open_article_in_browser(&url_for_err, cx);
                                                        }))
                                                        .child("Open ↗"),
                                                )
                                                .child(
                                                    div()
                                                        .id("reader-dismiss-full-err")
                                                        .cursor_pointer()
                                                        .px_1p5()
                                                        .text_xs()
                                                        .text_color(t.fg_muted)
                                                        .on_click(cx.listener(move |this, _, _, cx| {
                                                            this.full_fetch_errors.remove(&id);
                                                            cx.notify();
                                                        }))
                                                        .child("✕"),
                                                ),
                                        ),
                                )
                            })
                            // Saved AI Summary card
                            .when_some(article.ai_summary.clone(), |el, summary| {
                                el.child(
                                    div()
                                        .p_4()
                                        .rounded(t.radius())
                                        .bg(t.accent_soft)
                                        .border_1()
                                        .border_color(t.accent.opacity(0.35))
                                        .flex()
                                        .flex_col()
                                        .gap_1p5()
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_weight(gpui::FontWeight::BOLD)
                                                .text_color(t.accent)
                                                .child("✦ AI EXECUTIVE SUMMARY"),
                                        )
                                        .child(
                                            div()
                                                .text_sm()
                                                .line_height(px(21.0))
                                                .text_color(t.fg_bright)
                                                .child(summary),
                                        ),
                                )
                            })
                            // Saved AI Key Takeaways card
                            .when_some(article.ai_takeaways.clone(), |el, takeaways| {
                                el.child(
                                    div()
                                        .p_4()
                                        .rounded(t.radius())
                                        .bg(t.green.opacity(0.10))
                                        .border_1()
                                        .border_color(t.green.opacity(0.35))
                                        .flex()
                                        .flex_col()
                                        .gap_1p5()
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_weight(gpui::FontWeight::BOLD)
                                                .text_color(t.green)
                                                .child("✦ KEY TAKEAWAYS"),
                                        )
                                        .child(
                                            div()
                                                .text_sm()
                                                .line_height(px(21.0))
                                                .text_color(t.fg_bright)
                                                .child(takeaways),
                                        ),
                                )
                            })
                            // Ephemeral AI Analysis / Q&A card
                            .when(show_ephemeral, |el| {
                                let title = self
                                    .ai_ephemeral_title
                                    .clone()
                                    .unwrap_or_else(|| "Agent Insight".into());
                                let out = self.ai_ephemeral_output.clone().unwrap_or_default();
                                let agent = self
                                    .ai_ephemeral_agent
                                    .clone()
                                    .unwrap_or_else(|| active_agent.clone());
                                el.child(
                                    div()
                                        .p_4()
                                        .rounded(t.radius())
                                        .bg(t.magenta.opacity(0.10))
                                        .border_1()
                                        .border_color(t.magenta.opacity(0.35))
                                        .flex()
                                        .flex_col()
                                        .gap_1p5()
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
                                                            "✦ {} ({})",
                                                            title.to_uppercase(),
                                                            agent
                                                        )),
                                                )
                                                .child(
                                                    div()
                                                        .id("dismiss-ephemeral-ai")
                                                        .cursor_pointer()
                                                        .text_xs()
                                                        .text_color(t.fg_muted)
                                                        .on_click(cx.listener(|this, _, _, cx| {
                                                            this.ai_ephemeral_output = None;
                                                            cx.notify();
                                                        }))
                                                        .child("✕"),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .text_sm()
                                                .line_height(px(21.0))
                                                .text_color(t.fg_bright)
                                                .child(out),
                                        ),
                                )
                            })
                            // Article metadata eyebrow
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap_2()
                                    .text_xs()
                                    .text_color(t.fg_muted)
                                    .child(
                                        div()
                                            .id("reader-meta-feed-link")
                                            .cursor_pointer()
                                            .px_2()
                                            .py_0p5()
                                            .rounded(t.small_radius())
                                            .bg(t.accent_soft)
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(t.accent)
                                            .hover(|s| s.opacity(0.85))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.select_nav(NavTarget::Feed(feed_id), cx);
                                            }))
                                            .child(article.feed_title.clone()),
                                    )
                                    .child(
                                        div()
                                            .id("reader-meta-cat-link")
                                            .cursor_pointer()
                                            .hover(|s| s.text_color(t.fg_bright).underline())
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                if !feed_category.is_empty() {
                                                    this.select_nav(
                                                        NavTarget::Category(feed_category.clone()),
                                                        cx,
                                                    );
                                                }
                                            }))
                                            .child(article.feed_category.clone()),
                                    )
                                    .when_some(article.author.clone(), |d, a| {
                                        d.child(format!("· By {a}"))
                                    })
                                    .child(format!("· {}", article.published_at.format("%b %d, %Y · %H:%M")))
                                    .child(format!("· {} min read", article.reading_time_minutes()))
                                    .when(viewing_full, |d| {
                                        d.child(
                                            div()
                                                .px_1p5()
                                                .py_0p5()
                                                .rounded(t.small_radius())
                                                .bg(t.green.opacity(0.16))
                                                .text_color(t.green)
                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                .child("Full Text"),
                                        )
                                    }),
                            )
                            // Article Title
                            .child(
                                div()
                                    .id("reader-article-title")
                                    .text_2xl()
                                    .line_height(px(34.0))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(t.fg_bright)
                                    .on_mouse_down(
                                        MouseButton::Middle,
                                        cx.listener(move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.open_article_in_browser(&url_for_title_mid, cx);
                                        }),
                                    )
                                    .child(article.title.clone()),
                            )
                            // Lead hero image
                            .when_some(hero_path, |el, path| {
                                el.child(
                                    div()
                                        .w_full()
                                        .max_h(px(340.0))
                                        .rounded(t.radius())
                                        .overflow_hidden()
                                        .bg(t.bg_dark)
                                        .child(
                                            img(path)
                                                .w_full()
                                                .max_h(px(340.0))
                                                .object_fit(ObjectFit::Cover),
                                        ),
                                )
                            })
                            // Divider
                            .child(div().w_full().h(px(1.0)).bg(t.border_subtle))
                            // Article body blocks
                            .child(content_col)
                            .when_some(self.render_related_archive_strip(id, cx), |el, strip| {
                                el.child(strip)
                            })
                            .when(show_teaser_hint, |el| {
                                el.child(
                                    div()
                                        .mt_2()
                                        .p_3p5()
                                        .rounded(t.small_radius())
                                        .bg(t.bg_dark)
                                        .border_1()
                                        .border_color(t.border_subtle)
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap_3()
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(t.fg_muted)
                                                .child("This feed only provided a short excerpt."),
                                        )
                                        .child(
                                            div()
                                                .id("reader-teaser-fetch-btn")
                                                .cursor_pointer()
                                                .px_3()
                                                .py_1()
                                                .rounded(t.small_radius())
                                                .bg(t.accent_soft)
                                                .text_xs()
                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                .text_color(t.accent)
                                                .hover(|s| s.opacity(0.85))
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.fetch_full_article_for(id, false, cx);
                                                }))
                                                .child("Fetch Full Article (F)"),
                                        ),
                                )
                            })
                            .child(div().h(px(32.0))),
                    ),
            )
            .into_any_element()
    }

    fn render_related_archive_strip(
        &self,
        article_id: i64,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        let hits = match self.storage.lock() {
            Ok(db) => db.find_related_articles(article_id, 5).unwrap_or_default(),
            Err(_) => return None,
        };
        if hits.is_empty() {
            return None;
        }
        let t = self.theme.clone();
        let mut rows = div().flex().flex_col().gap_1p5();
        for hit in hits {
            let related_id = hit.article_id;
            let related_id_mid = related_id;
            let concepts = hit
                .shared_concepts
                .iter()
                .take(3)
                .cloned()
                .collect::<Vec<_>>()
                .join(" · ");
            let meta = if hit.feed_category.is_empty() {
                hit.feed_title.clone()
            } else {
                format!("{} · {}", hit.feed_title, hit.feed_category)
            };
            rows = rows.child(
                div()
                    .id(("related-archive-row", related_id as usize))
                    .cursor_pointer()
                    .px_3()
                    .py_2()
                    .rounded(t.small_radius())
                    .bg(t.bg_dark)
                    .border_1()
                    .border_color(t.border_subtle)
                    .hover(|style| style.bg(t.accent_soft))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.open_article_in_reader(related_id, cx);
                    }))
                    .on_mouse_down(
                        MouseButton::Middle,
                        cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.open_article_in_reader(related_id_mid, cx);
                        }),
                    )
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.fg_bright)
                            .child(truncate_clean(&hit.title, 90)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .text_xs()
                            .text_color(t.fg_muted)
                            .child(meta)
                            .when(!concepts.is_empty(), |row| {
                                row.child(
                                    div()
                                        .px_1p5()
                                        .py_0p5()
                                        .rounded(t.small_radius())
                                        .bg(t.accent_soft)
                                        .text_color(t.accent)
                                        .child(concepts),
                                )
                            }),
                    ),
            );
        }

        Some(
            div()
                .mt_4()
                .p_4()
                .rounded(t.radius())
                .bg(t.bg)
                .border_1()
                .border_color(t.border_subtle)
                .flex()
                .flex_col()
                .gap_2p5()
                .child(
                    div()
                        .text_xs()
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(t.fg_muted)
                        .child("RELATED IN ARCHIVE"),
                )
                .child(rows)
                .into_any_element(),
        )
    }

    pub fn render_video_card(
        &self,
        idx: usize,
        video_url: String,
        thumbnail_url: Option<String>,
        title: Option<String>,
        provider: VideoProvider,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = self.theme.clone();
        let is_playing = self.playing_video_url.as_deref() == Some(video_url.as_str());
        let thumb_path = if self.settings.show_thumbnails {
            thumbnail_url
                .as_ref()
                .and_then(|u| self.image_paths.get(u))
                .and_then(|p| p.clone())
        } else {
            None
        };

        let provider_color = match provider {
            VideoProvider::YouTube => t.red,
            VideoProvider::Vimeo => t.cyan,
            VideoProvider::PeerTube => t.orange,
            VideoProvider::Direct => t.accent,
        };
        let frame_h = (self.settings.reader_max_width.clamp(480.0, 740.0) * 9.0 / 16.0).round();
        let display_title = title
            .clone()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| video_url.clone());

        let url_for_frame = video_url.clone();
        let title_for_frame = title.clone();
        let url_for_play = video_url.clone();
        let title_for_play = title.clone();
        let url_for_browser = video_url.clone();

        div()
            .w_full()
            .rounded(t.radius())
            .overflow_hidden()
            .bg(t.bg_dark)
            .border_1()
            .border_color(if is_playing {
                t.accent
            } else {
                t.border_subtle
            })
            .flex()
            .flex_col()
            // 16:9 preview surface
            .child(
                div()
                    .id(("video-card-frame", idx))
                    .cursor_pointer()
                    .relative()
                    .w_full()
                    .h(px(frame_h))
                    .bg(t.bg_darker)
                    .overflow_hidden()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this.playing_video_url.as_deref() == Some(url_for_frame.as_str()) {
                            this.stop_video_pip(cx);
                        } else {
                            this.play_video_pip(
                                url_for_frame.clone(),
                                title_for_frame.clone(),
                                provider,
                                cx,
                            );
                        }
                    }))
                    .when_some(thumb_path, |el, path| {
                        el.child(
                            img(path)
                                .size_full()
                                .object_fit(ObjectFit::Cover),
                        )
                    })
                    // Subtle scrim for play button legibility
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .bg(gpui::black().opacity(0.32))
                            .hover(|s| s.bg(gpui::black().opacity(0.20))),
                    )
                    // Top-left provider & live playback badge
                    .child(
                        div()
                            .absolute()
                            .top_3()
                            .left_3()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .child(
                                div()
                                    .px_2()
                                    .py_0p5()
                                    .rounded(t.small_radius())
                                    .bg(gpui::black().opacity(0.72))
                                    .border_1()
                                    .border_color(provider_color.opacity(0.65))
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(provider_color)
                                    .child(format!("▶ {}", provider.label())),
                            )
                            .when(is_playing, |el| {
                                el.child(
                                    div()
                                        .px_2()
                                        .py_0p5()
                                        .rounded(t.small_radius())
                                        .bg(t.accent)
                                        .text_xs()
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(t.accent_fg)
                                        .child("● Playing in PiP"),
                                )
                            }),
                    )
                    // Centered circular Play / Stop CTA
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                div()
                                    .w(px(64.0))
                                    .h(px(64.0))
                                    .rounded(px(999.0))
                                    .bg(if is_playing {
                                        t.accent
                                    } else {
                                        gpui::black().opacity(0.72)
                                    })
                                    .border_2()
                                    .border_color(if is_playing {
                                        t.accent_fg
                                    } else {
                                        gpui::white().opacity(0.9)
                                    })
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_xl()
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(if is_playing {
                                        t.accent_fg
                                    } else {
                                        gpui::white()
                                    })
                                    .child(if is_playing { "■" } else { "▶" }),
                            ),
                    ),
            )
            // Compact footer bar with title, Play PiP, and Browser fallback
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .px_3p5()
                    .py_2p5()
                    .bg(t.bg_dark)
                    .border_t_1()
                    .border_color(t.border_subtle)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w(px(0.0))
                            .gap_0p5()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.fg_bright)
                                    .truncate()
                                    .child(display_title),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(t.fg_subtle)
                                    .child("Press P for floating PiP (mpv)"),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .flex_shrink_0()
                            .child(
                                div()
                                    .id(("video-play-pip", idx))
                                    .cursor_pointer()
                                    .px_2p5()
                                    .py_1()
                                    .rounded(t.small_radius())
                                    .bg(t.accent)
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.accent_fg)
                                    .hover(|s| s.opacity(0.9))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if this.playing_video_url.as_deref()
                                            == Some(url_for_play.as_str())
                                        {
                                            this.stop_video_pip(cx);
                                        } else {
                                            this.play_video_pip(
                                                url_for_play.clone(),
                                                title_for_play.clone(),
                                                provider,
                                                cx,
                                            );
                                        }
                                    }))
                                    .child(if is_playing {
                                        "■ Stop PiP"
                                    } else {
                                        "▶ Play PiP"
                                    }),
                            )
                            .child(
                                div()
                                    .id(("video-open-browser", idx))
                                    .cursor_pointer()
                                    .px_2p5()
                                    .py_1()
                                    .rounded(t.small_radius())
                                    .bg(t.bg_elevated)
                                    .border_1()
                                    .border_color(t.border_subtle)
                                    .text_xs()
                                    .text_color(t.fg)
                                    .hover(|s| s.bg(t.surface_hover).text_color(t.fg_bright))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.open_article_in_browser(&url_for_browser, cx);
                                    }))
                                    .child("Browser ↗"),
                            ),
                    ),
            )
    }

    /// Feedly Leo-style AI Daily Briefing workspace.
    pub fn render_briefing_view(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = self.theme.clone();
        let active_agent = self.active_agent_label();
        let selected_digest = self
            .selected_digest_id
            .and_then(|id| self.digests.iter().find(|d| d.id == id))
            .or_else(|| self.digests.first());

        let mut history_col = div()
            .flex()
            .flex_col()
            .w(px(248.0))
            .flex_shrink_0()
            .h_full()
            .bg(t.bg_dark)
            .border_r_1()
            .border_color(t.border_subtle)
            .p_3()
            .gap_1p5()
            .child(
                div()
                    .text_xs()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(t.fg_subtle)
                    .pb_1()
                    .child("PAST EDITIONS"),
            );

        for digest in &self.digests {
            let d_id = digest.id;
            let digest_window = digest.window;
            let active = selected_digest.is_some_and(|s| s.id == d_id);
            let t_d = t.clone();
            let dup_note = DailyBriefEdition::from_digest_content(&digest.content)
                .filter(|ed| ed.duplicates_filtered > 0)
                .map(|ed| format!(" · {} dupes merged", ed.duplicates_filtered))
                .unwrap_or_default();
            history_col = history_col.child(
                div()
                    .id(("digest-hist", d_id as usize))
                    .cursor_pointer()
                    .px_2p5()
                    .py_2()
                    .rounded(t_d.small_radius())
                    .bg(if active {
                        t_d.accent_soft
                    } else {
                        gpui::transparent_black()
                    })
                    .hover(|s| {
                        s.bg(if active {
                            t_d.accent_soft
                        } else {
                            t_d.surface_hover
                        })
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let previous_window = this.selected_digest_id.and_then(|id| {
                            this.digests
                                .iter()
                                .find(|digest| digest.id == id)
                                .map(|digest| digest.window)
                        });
                        this.selected_digest_id = Some(d_id);
                        if previous_window != Some(digest_window) {
                            this.sense_error = None;
                        }
                        this.load_sense_for_window(digest_window);
                        this.digest_scroll.set_offset(point(px(0.0), px(0.0)));
                        this.record_nav_history();
                        cx.notify();
                    }))
                    .child(
                        div()
                            .text_sm()
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(if active { t_d.fg_bright } else { t_d.fg })
                            .child(digest.title.clone()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(t_d.fg_muted)
                            .child(format!(
                                "{} · {} · via {}{}",
                                digest.scope.label(),
                                digest.window.short_label(),
                                digest.agent_name,
                                dup_note
                            )),
                    ),
            );
        }

        let content_pane = if let Some(digest) = selected_digest {
            if let Some(edition) = DailyBriefEdition::from_digest_content(&digest.content) {
                let filtered =
                    filter_daily_brief_edition(&edition, &self.settings.mute_keywords);
                self.render_news_front_page(digest, &filtered, cx)
                    .into_any_element()
            } else {
                // Graceful fallback for legacy plain-text digests.
                let mut lines_col = div().flex().flex_col().gap_2p5();
                for line in digest.content.lines() {
                    let trimmed = line.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    let is_section = trimmed.len() <= 48
                        && trimmed
                            .chars()
                            .filter(|c| c.is_alphabetic())
                            .all(|c| c.is_uppercase())
                        && trimmed.chars().any(|c| c.is_alphabetic());

                    if is_section {
                        lines_col = lines_col.child(
                            div()
                                .pt_3()
                                .text_xs()
                                .font_weight(gpui::FontWeight::BOLD)
                                .text_color(t.accent)
                                .child(trimmed.to_string()),
                        );
                    } else {
                        lines_col = lines_col.child(
                            div()
                                .text_sm()
                                .line_height(px(22.0))
                                .text_color(t.fg)
                                .child(trimmed.to_string()),
                        );
                    }
                }

                div()
                    .id("digest-content-scroll")
                    .flex_1()
                    .min_w(px(0.0))
                    .h_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.digest_scroll)
                    .p_8()
                    .flex()
                    .flex_col()
                    .items_center()
                    .child(
                        div()
                            .w_full()
                            .max_w(px(760.0))
                            .p_6()
                            .rounded(t.radius())
                            .bg(t.bg_dark)
                            .border_1()
                            .border_color(t.border_subtle)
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
                                            .text_xl()
                                            .font_weight(gpui::FontWeight::BOLD)
                                            .text_color(t.fg_bright)
                                            .child(digest.title.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .px_2()
                                            .py_0p5()
                                            .rounded(t.small_radius())
                                            .bg(t.magenta.opacity(0.16))
                                            .text_color(t.magenta)
                                            .child(format!("✦ {}", digest.agent_name)),
                                    ),
                            )
                            .child(div().w_full().h(px(1.0)).bg(t.border_subtle))
                            .child(lines_col),
                    )
                    .into_any_element()
            }
        } else {
            div()
                .flex_1()
                .h_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_3()
                .p_8()
                .child(div().text_2xl().text_color(t.magenta).child("✦"))
                .child(
                    div()
                        .text_xl()
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(t.fg_bright)
                        .child("Omafeeds Daily Front Page"),
                )
                .child(
                    div()
                        .max_w(px(480.0))
                        .text_sm()
                        .text_color(t.fg_muted)
                        .child(format!(
                            "Build a deduplicated news front page from your feeds using '{active_agent}'. Overlapping stories across feeds are merged into single cards."
                        )),
                )
                .child(
                    div()
                        .id("briefing-empty-gen")
                        .cursor_pointer()
                        .mt_2()
                        .px_4()
                        .py_2()
                        .rounded(t.small_radius())
                        .bg(t.accent)
                        .text_sm()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(t.accent_fg)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.generate_daily_briefing(cx);
                        }))
                        .child(if self.digest_busy {
                            "✦ Curating Front Page…"
                        } else {
                            match &self.brief_scope {
                                BriefScope::AllFeeds => match self.brief_window {
                                    BriefWindow::Today => "✦ Generate Today's Edition",
                                    BriefWindow::CatchUp48h => "✦ Generate 48h Catch-Up",
                                    BriefWindow::ThisWeek => "✦ Generate Weekly Brief",
                                },
                                BriefScope::Category(_) => "✦ Generate Category Brief",
                            }
                        }),
                )
                .into_any_element()
        };

        let show_history = !self.focus_mode && self.show_digest_history && !self.digests.is_empty();

        let mut window_switcher = div()
            .flex()
            .items_center()
            .p_0p5()
            .rounded(t.small_radius())
            .bg(t.bg)
            .border_1()
            .border_color(t.border_subtle);

        for win in BriefWindow::all() {
            let active = self.brief_window == win;
            let t_w = t.clone();
            window_switcher = window_switcher.child(
                div()
                    .id(gpui::SharedString::from(format!(
                        "brief-window-{}",
                        win.as_db_str()
                    )))
                    .cursor_pointer()
                    .px_2p5()
                    .py_1()
                    .rounded(t_w.small_radius())
                    .text_xs()
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .bg(if active {
                        t_w.accent
                    } else {
                        gpui::transparent_black()
                    })
                    .text_color(if active { t_w.accent_fg } else { t_w.fg_muted })
                    .hover(|s| {
                        if active {
                            s
                        } else {
                            s.bg(t_w.surface_hover).text_color(t_w.fg_bright)
                        }
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.set_brief_window(win, cx);
                    }))
                    .child(win.short_label()),
            );
        }

        let active_category_scope = self.brief_scope.category_name().map(str::to_string);

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.0))
            .h_full()
            .bg(t.bg)
            // Top editorial bar
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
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
                                    .text_base()
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(t.fg_bright)
                                    .child("✦ Omafeeds Daily"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .px_2()
                                    .py_0p5()
                                    .rounded(t.small_radius())
                                    .bg(t.bg_elevated)
                                    .text_color(t.fg_muted)
                                    .child(format!("Editor: {active_agent}")),
                            )
                            .when_some(active_category_scope, |el, cat| {
                                el.child(
                                    div()
                                        .id("briefing-clear-scope")
                                        .cursor_pointer()
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .text_xs()
                                        .px_2()
                                        .py_0p5()
                                        .rounded(t.small_radius())
                                        .bg(t.magenta.opacity(0.16))
                                        .border_1()
                                        .border_color(t.magenta.opacity(0.45))
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(t.magenta)
                                        .hover(|s| s.opacity(0.85))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.reset_brief_scope(cx);
                                        }))
                                        .child(format!("Folder: {cat} ×")),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(window_switcher)
                            .when(!self.digests.is_empty(), |el| {
                                let count = self.digests.len();
                                el.child(
                                    div()
                                        .id("briefing-history-toggle")
                                        .cursor_pointer()
                                        .px_2p5()
                                        .py_1p5()
                                        .rounded(t.small_radius())
                                        .bg(if show_history {
                                            t.accent_soft
                                        } else {
                                            t.bg_elevated
                                        })
                                        .border_1()
                                        .border_color(if show_history {
                                            t.accent
                                        } else {
                                            t.border_subtle
                                        })
                                        .text_xs()
                                        .text_color(if show_history {
                                            t.accent
                                        } else {
                                            t.fg_muted
                                        })
                                        .hover(|s| s.text_color(t.fg_bright))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.show_digest_history = !this.show_digest_history;
                                            cx.notify();
                                        }))
                                        .child(format!("Editions ({count})")),
                                )
                            })
                            .child(
                                div()
                                    .id("briefing-wire-toggle")
                                    .cursor_pointer()
                                    .px_2p5()
                                    .py_1p5()
                                    .rounded(t.small_radius())
                                    .bg(if self.show_breaking_wire {
                                        t.red.opacity(0.16)
                                    } else {
                                        t.bg_elevated
                                    })
                                    .border_1()
                                    .border_color(if self.show_breaking_wire {
                                        t.red.opacity(0.5)
                                    } else {
                                        t.border_subtle
                                    })
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(if self.show_breaking_wire {
                                        t.red
                                    } else {
                                        t.fg_muted
                                    })
                                    .hover(|s| s.opacity(0.88))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.show_breaking_wire = !this.show_breaking_wire;
                                        cx.notify();
                                    }))
                                    .child("● Wire"),
                            )
                            .child(
                                div()
                                    .id("briefing-catch-up-btn")
                                    .cursor_pointer()
                                    .px_3p5()
                                    .py_1p5()
                                    .rounded(t.small_radius())
                                    .bg(t.bg_elevated)
                                    .border_1()
                                    .border_color(t.border_subtle)
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.fg)
                                    .hover(|style| style.bg(t.surface_hover).text_color(t.fg_bright))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.catch_up_to_edition(cx);
                                    }))
                                    .child("Catch up"),
                            )
                            .child(
                                div()
                                    .id("briefing-generate-btn")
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
                                        this.generate_daily_briefing(cx);
                                    }))
                                    .child(if self.digest_busy {
                                        "✦ Curating…"
                                    } else {
                                        "↻ Refresh Brief"
                                    }),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_1()
                    .min_w(px(0.0))
                    .min_h(px(0.0))
                    .when(show_history, |el| el.child(history_col))
                    .child(content_pane)
                    .when(!self.focus_mode && self.show_breaking_wire, |el| {
                        el.child(self.render_breaking_wire_sidebar(cx))
                    }),
            )
    }

    fn render_breaking_wire_sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme.clone();
        let mut items_col = div().flex().flex_col();

        if self.breaking_articles.is_empty() {
            items_col = items_col.child(
                div()
                    .p_4()
                    .text_xs()
                    .text_color(t.fg_muted)
                    .child("No incoming stories yet. Sync your feeds to populate the live wire."),
            );
        } else {
            for article in self.breaking_articles.iter().take(25) {
                let art_id = article.id;
                let unread = !article.is_read;
                let t_a = t.clone();
                let article_for_ctx = article.clone();
                let mid_url = article.url.clone();
                let watch_hits = matched_watchlist_topics(
                    article,
                    &self.settings.watchlist_topics,
                    &self.settings.mute_keywords,
                );
                let is_watched = !watch_hits.is_empty();
                items_col = items_col.child(
                    div()
                        .id(("wire-item", art_id as usize))
                        .cursor_pointer()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .px_3p5()
                        .py_2p5()
                        .border_b_1()
                        .border_color(t_a.border_subtle)
                        .when(is_watched, |el| {
                            el.bg(t_a.yellow.opacity(0.09))
                                .border_l_2()
                                .border_color(t_a.yellow)
                        })
                        .hover(|s| s.bg(t_a.surface_hover))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.open_article_in_reader(art_id, cx);
                        }))
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                                cx.stop_propagation();
                                this.open_article_context_menu(
                                    ev.position,
                                    &article_for_ctx,
                                    false,
                                    cx,
                                );
                            }),
                        )
                        .on_mouse_down(
                            MouseButton::Middle,
                            cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.middle_click_open_article(art_id, &mid_url, cx);
                            }),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap_1p5()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_1p5()
                                        .min_w(px(0.0))
                                        .when(unread, |el| {
                                            el.child(
                                                div()
                                                    .w(px(6.0))
                                                    .h(px(6.0))
                                                    .flex_shrink_0()
                                                    .rounded(px(3.0))
                                                    .bg(if is_watched { t_a.yellow } else { t_a.red }),
                                            )
                                        })
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                .text_color(if unread {
                                                    t_a.accent
                                                } else {
                                                    t_a.fg_muted
                                                })
                                                .truncate()
                                                .child(article.feed_title.clone()),
                                        ),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .flex_shrink_0()
                                        .text_color(if unread { t_a.red } else { t_a.fg_subtle })
                                        .child(article.relative_time()),
                                ),
                        )
                        .child(
                            div()
                                .text_xs()
                                .line_height(px(17.0))
                                .font_weight(if unread {
                                    gpui::FontWeight::SEMIBOLD
                                } else {
                                    gpui::FontWeight::NORMAL
                                })
                                .text_color(if unread { t_a.fg_bright } else { t_a.fg })
                                .child(article.title.clone()),
                        )
                        .when(is_watched, |el| {
                            let mut badges = div().flex().flex_wrap().items_center().gap_1();
                            for topic in watch_hits.iter().take(2) {
                                badges = badges.child(
                                    div()
                                        .px_1p5()
                                        .py_0p5()
                                        .rounded(t_a.small_radius())
                                        .bg(t_a.yellow.opacity(0.18))
                                        .text_xs()
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(t_a.yellow)
                                        .child(format!("★ {topic}")),
                                );
                            }
                            if watch_hits.len() > 2 {
                                badges = badges.child(
                                    div()
                                        .text_xs()
                                        .text_color(t_a.yellow)
                                        .child(format!("+{}", watch_hits.len() - 2)),
                                );
                            }
                            el.child(badges)
                        })
                        .when(!article.feed_category.is_empty(), |el| {
                            el.child(
                                div()
                                    .text_xs()
                                    .text_color(t_a.fg_subtle)
                                    .truncate()
                                    .child(article.feed_category.clone()),
                            )
                        }),
                );
            }
        }

        div()
            .flex()
            .flex_col()
            .w(px(300.0))
            .flex_shrink_0()
            .h_full()
            .bg(t.bg_dark)
            .border_l_1()
            .border_color(t.border_subtle)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px_3p5()
                    .py_2p5()
                    .border_b_1()
                    .border_color(t.border_subtle)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .child(div().w(px(7.0)).h(px(7.0)).rounded(px(4.0)).bg(t.red))
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(t.fg_bright)
                                    .child("BREAKING NEWS"),
                            ),
                    )
                    .child(
                        div()
                            .id("wire-sync-feeds-btn")
                            .cursor_pointer()
                            .px_2()
                            .py_0p5()
                            .rounded(t.small_radius())
                            .bg(t.bg_elevated)
                            .text_xs()
                            .text_color(t.fg_muted)
                            .hover(|s| s.bg(t.surface_hover).text_color(t.fg_bright))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.refresh_all_feeds(cx);
                            }))
                            .child(if self.refreshing {
                                "Syncing…"
                            } else {
                                "↻ Sync"
                            }),
                    ),
            )
            .child(
                div()
                    .id("breaking-wire-scroll")
                    .flex_1()
                    .min_h(px(0.0))
                    .overflow_y_scroll()
                    .track_scroll(&self.breaking_wire_scroll)
                    .child(items_col),
            )
    }

    fn render_news_front_page(
        &self,
        digest: &crate::models::DigestRecord,
        edition: &DailyBriefEdition,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = self.theme.clone();
        let active_agent = self.active_agent_label();
        let date_label = digest
            .created_at
            .with_timezone(&chrono::Local)
            .format("%A, %B %d, %Y · %H:%M")
            .to_string();
        let connections_button = self.render_find_connections_button(edition.window, cx);
        let sense_bands = self.render_cross_feed_bands(edition.window, cx);

        let mut page = div()
            .w_full()
            .max_w(px(1080.0))
            .flex()
            .flex_col()
            .gap_6()
            // Live refreshing banner if regenerating in the background
            .when(self.digest_busy, |el| {
                el.child(
                    div()
                        .px_4()
                        .py_2p5()
                        .rounded(t.small_radius())
                        .bg(t.magenta.opacity(0.14))
                        .border_1()
                        .border_color(t.magenta.opacity(0.4))
                        .text_xs()
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(t.magenta)
                        .child(format!(
                            "✦ Filtering duplicate stories and building a fresh front page with {active_agent}…"
                        )),
                )
            })
            // Newspaper Masthead
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .pb_4()
                    .border_b_2()
                    .border_color(t.border_subtle)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .flex_wrap()
                            .gap_2()
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_0p5()
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_weight(gpui::FontWeight::BOLD)
                                            .text_color(t.accent)
                                            .child(date_label.to_uppercase()),
                                    )
                                    .child(
                                        div()
                                            .text_2xl()
                                            .font_weight(gpui::FontWeight::EXTRA_BOLD)
                                            .text_color(t.fg_bright)
                                            .child(if edition.masthead.is_empty() {
                                                "OMAFEEDS DAILY".to_string()
                                            } else {
                                                edition.masthead.clone()
                                            }),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .flex_wrap()
                                    .gap_1p5()
                                    .child(
                                        div()
                                            .text_xs()
                                            .px_2p5()
                                            .py_1()
                                            .rounded(t.small_radius())
                                            .bg(t.accent_soft)
                                            .text_color(t.accent)
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .child(format!(
                                                "{} · {}",
                                                edition.scope.label(),
                                                edition.window.label()
                                            )),
                                    )
                                    .when(edition.duplicates_filtered > 0, |d| {
                                        d.child(
                                            div()
                                                .text_xs()
                                                .px_2p5()
                                                .py_1()
                                                .rounded(t.small_radius())
                                                .bg(t.green.opacity(0.15))
                                                .text_color(t.green)
                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                .child(format!(
                                                    "✓ {} duplicate{} merged",
                                                    edition.duplicates_filtered,
                                                    if edition.duplicates_filtered == 1 {
                                                        ""
                                                    } else {
                                                        "s"
                                                    }
                                                )),
                                        )
                                    })
                                    .when(edition.total_articles_considered > 0, |d| {
                                        d.child(
                                            div()
                                                .text_xs()
                                                .px_2p5()
                                                .py_1()
                                                .rounded(t.small_radius())
                                                .bg(t.bg_elevated)
                                                .text_color(t.fg_muted)
                                                .child(format!(
                                                    "{} feed items scanned",
                                                    edition.total_articles_considered
                                                )),
                                        )
                                    })
                                    .child(
                                        div()
                                            .text_xs()
                                            .px_2p5()
                                            .py_1()
                                            .rounded(t.small_radius())
                                            .bg(t.magenta.opacity(0.15))
                                            .text_color(t.magenta)
                                            .child(format!("✦ {}", digest.agent_name)),
                                    )
                                    .child(connections_button),
                            ),
                    )
                    .when(!edition.edition_summary.is_empty(), |el| {
                        el.child(
                            div()
                                .text_sm()
                                .line_height(px(22.0))
                                .text_color(t.fg_muted)
                                .child(edition.edition_summary.clone()),
                        )
                    }),
            );

        // Hero Lead Story
        if let Some(lead) = &edition.lead_story {
            page = page.child(self.render_brief_lead_story(lead, cx));
        }

        // Top Stories Grid
        if !edition.top_stories.is_empty() {
            let mut grid = div().flex().flex_wrap().gap_4().w_full();
            for (idx, story) in edition.top_stories.iter().enumerate() {
                grid = grid.child(self.render_brief_story_card(
                    story,
                    format!("top-{idx}"),
                    true,
                    cx,
                ));
            }
            page = page.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(t.accent)
                                    .child("TOP STORIES"),
                            )
                            .child(div().flex_1().h(px(1.0)).bg(t.border_subtle)),
                    )
                    .child(grid),
            );
        }

        // Thematic News Desks / Sections
        for (s_idx, section) in edition.sections.iter().enumerate() {
            let mut sec_grid = div().flex().flex_wrap().gap_3p5().w_full();
            for (idx, story) in section.stories.iter().enumerate() {
                sec_grid = sec_grid.child(self.render_brief_story_card(
                    story,
                    format!("sec-{s_idx}-{idx}"),
                    false,
                    cx,
                ));
            }
            page = page.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .pt_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .w(px(3.0))
                                    .h(px(14.0))
                                    .rounded(px(2.0))
                                    .bg(t.accent),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(t.fg_bright)
                                    .child(section.title.clone()),
                            )
                            .child(div().flex_1().h(px(1.0)).bg(t.border_subtle)),
                    )
                    .child(sec_grid),
            );
        }

        if let Some(bands) = sense_bands {
            page = page.child(bands);
        }

        // Worth a Deep Read Strip
        if !edition.deep_reads.is_empty() {
            let mut deep_grid = div().flex().flex_wrap().gap_3p5().w_full();
            for (idx, story) in edition.deep_reads.iter().enumerate() {
                deep_grid = deep_grid.child(self.render_brief_story_card(
                    story,
                    format!("deep-{idx}"),
                    false,
                    cx,
                ));
            }
            page = page.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .p_5()
                    .rounded(t.radius())
                    .bg(t.bg_dark)
                    .border_1()
                    .border_color(t.border_subtle)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(t.magenta)
                                    .child("✦ WORTH A DEEP READ"),
                            )
                            .child(div().flex_1().h(px(1.0)).bg(t.border_subtle)),
                    )
                    .child(deep_grid),
            );
        }

        div()
            .id("digest-content-scroll")
            .flex_1()
            .min_w(px(0.0))
            .h_full()
            .overflow_y_scroll()
            .track_scroll(&self.digest_scroll)
            .px_6()
            .py_6()
            .flex()
            .flex_col()
            .items_center()
            .child(page)
    }

    fn render_brief_lead_story(
        &self,
        story: &BriefStory,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = self.theme.clone();
        let art_id = story.article_id;
        let url_open = story.url.clone();
        let url_mid = story.url.clone();
        let story_for_ctx = story.clone();
        let hero_path = if self.settings.show_thumbnails {
            story
                .image_url
                .as_ref()
                .and_then(|u| self.image_paths.get(u))
                .and_then(|p| p.clone())
        } else {
            None
        };

        let coverage_row = self.render_brief_coverage_chips(story, "lead", cx);

        div()
            .id(("brief-lead", art_id as usize))
            .cursor_pointer()
            .w_full()
            .rounded(t.radius())
            .bg(t.bg_dark)
            .border_1()
            .border_color(t.border_subtle)
            .overflow_hidden()
            .hover(|s| s.border_color(t.accent))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.open_article_in_reader(art_id, cx);
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    this.open_brief_story_context_menu(ev.position, story_for_ctx.clone(), cx);
                }),
            )
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.middle_click_open_article(art_id, &url_mid, cx);
                }),
            )
            .child(div().w_full().h(px(3.0)).bg(t.accent))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap_6()
                    .p_6()
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .flex()
                            .flex_col()
                            .gap_3()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_weight(gpui::FontWeight::BOLD)
                                            .px_2()
                                            .py_0p5()
                                            .rounded(t.small_radius())
                                            .bg(t.accent)
                                            .text_color(t.accent_fg)
                                            .child("LEAD STORY"),
                                    )
                                    .when(!story.category.is_empty(), |el| {
                                        el.child(
                                            div()
                                                .text_xs()
                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                .text_color(t.accent)
                                                .child(story.category.to_uppercase()),
                                        )
                                    })
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(t.fg_subtle)
                                            .child(format!(
                                                "{} · {}",
                                                story.source_name, story.published_label
                                            )),
                                    ),
                            )
                            .child(
                                div()
                                    .text_2xl()
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .line_height(px(32.0))
                                    .text_color(t.fg_bright)
                                    .child(story.headline.clone()),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .line_height(px(22.0))
                                    .text_color(t.fg)
                                    .child(story.summary.clone()),
                            )
                            .when(!story.why_it_matters.is_empty(), |el| {
                                el.child(
                                    div()
                                        .pl_3()
                                        .py_1()
                                        .border_l_2()
                                        .border_color(t.accent)
                                        .bg(t.accent_soft)
                                        .rounded_r(t.small_radius())
                                        .text_xs()
                                        .line_height(px(19.0))
                                        .text_color(t.fg)
                                        .child(format!("Why it matters: {}", story.why_it_matters)),
                                )
                            })
                            .when_some(coverage_row, |el, row| el.child(row))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .pt_1()
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(t.accent)
                                            .child("Read in Omafeeds →"),
                                    )
                                    .when(!url_open.is_empty(), |el| {
                                        let u = url_open.clone();
                                        el.child(
                                            div()
                                                .id(("brief-lead-ext", art_id as usize))
                                                .cursor_pointer()
                                                .px_2()
                                                .py_0p5()
                                                .rounded(t.small_radius())
                                                .bg(t.bg_elevated)
                                                .text_xs()
                                                .text_color(t.fg_muted)
                                                .hover(|s| {
                                                    s.bg(t.surface_hover).text_color(t.fg_bright)
                                                })
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.open_article_in_browser(&u, cx);
                                                }))
                                                .child("↗ Browser"),
                                        )
                                    }),
                            ),
                    )
                    .when_some(hero_path, |el, path| {
                        el.child(
                            div()
                                .w(px(340.0))
                                .h(px(230.0))
                                .flex_shrink_0()
                                .rounded(t.small_radius())
                                .overflow_hidden()
                                .bg(t.bg_elevated)
                                .child(
                                    img(path)
                                        .w(px(340.0))
                                        .h(px(230.0))
                                        .object_fit(ObjectFit::Cover),
                                ),
                        )
                    }),
            )
    }

    fn render_brief_story_card(
        &self,
        story: &BriefStory,
        key_prefix: String,
        show_thumb: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = self.theme.clone();
        let art_id = story.article_id;
        let url_open = story.url.clone();
        let url_mid = story.url.clone();
        let story_for_ctx = story.clone();
        let thumb_path = if show_thumb && self.settings.show_thumbnails {
            story
                .image_url
                .as_ref()
                .and_then(|u| self.image_paths.get(u))
                .and_then(|p| p.clone())
        } else {
            None
        };
        let coverage_row = self.render_brief_coverage_chips(story, &key_prefix, cx);

        div()
            .id(gpui::SharedString::from(format!("brief-card-{key_prefix}-{art_id}")))
            .cursor_pointer()
            .flex()
            .flex_col()
            .justify_between()
            .flex_1()
            .min_w(px(290.0))
            .rounded(t.radius())
            .bg(t.bg_dark)
            .border_1()
            .border_color(t.border_subtle)
            .overflow_hidden()
            .hover(|s| s.border_color(t.accent).bg(t.bg_elevated))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.open_article_in_reader(art_id, cx);
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    this.open_brief_story_context_menu(ev.position, story_for_ctx.clone(), cx);
                }),
            )
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.middle_click_open_article(art_id, &url_mid, cx);
                }),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .when_some(thumb_path, |el, path| {
                        el.child(
                            div()
                                .w_full()
                                .h(px(144.0))
                                .bg(t.bg_elevated)
                                .overflow_hidden()
                                .child(
                                    img(path)
                                        .w_full()
                                        .h(px(144.0))
                                        .object_fit(ObjectFit::Cover),
                                ),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .p_4()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(t.accent)
                                            .truncate()
                                            .child(story.source_name.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(t.fg_subtle)
                                            .flex_shrink_0()
                                            .child(story.published_label.clone()),
                                    ),
                            )
                            .child(
                                div()
                                    .text_base()
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .line_height(px(22.0))
                                    .text_color(t.fg_bright)
                                    .child(story.headline.clone()),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .line_height(px(19.0))
                                    .text_color(t.fg_muted)
                                    .child(story.summary.clone()),
                            )
                            .when(!story.why_it_matters.is_empty(), |el| {
                                el.child(
                                    div()
                                        .text_xs()
                                        .line_height(px(18.0))
                                        .text_color(t.fg)
                                        .child(format!("→ {}", story.why_it_matters)),
                                )
                            }),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .px_4()
                    .pb_3p5()
                    .when_some(coverage_row, |el, row| el.child(row))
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
                                    .child(story.category.clone()),
                            )
                            .when(!url_open.is_empty(), |el| {
                                let u = url_open.clone();
                                el.child(
                                    div()
                                        .id(gpui::SharedString::from(format!(
                                            "brief-ext-{key_prefix}-{art_id}"
                                        )))
                                        .cursor_pointer()
                                        .px_2()
                                        .py_0p5()
                                        .rounded(t.small_radius())
                                        .bg(t.bg_elevated)
                                        .text_xs()
                                        .text_color(t.fg_muted)
                                        .hover(|s| s.bg(t.surface_hover).text_color(t.fg_bright))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.open_article_in_browser(&u, cx);
                                        }))
                                        .child("↗"),
                                )
                            }),
                    ),
            )
    }

    fn render_brief_coverage_chips(
        &self,
        story: &BriefStory,
        prefix: &str,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Div> {
        if story.also_covered_by.is_empty() {
            return None;
        }
        let t = self.theme.clone();
        let source_count = story.source_count();
        let cache_key = story.coverage_cache_key();
        let is_busy = self.coverage_busy_key.as_deref() == Some(cache_key.as_str());
        let is_cached = self.coverage_cache.contains_key(&cache_key)
            || self.cached_coverage_keys.contains(&cache_key);
        let story_for_click = story.clone();

        let mut row = div().flex().flex_wrap().items_center().gap_1p5().child(
            div()
                .text_xs()
                .text_color(t.fg_subtle)
                .child("Also covered by:"),
        );
        for cov in &story.also_covered_by {
            let cov_id = cov.article_id;
            let cov_url = cov.url.clone();
            let t_c = t.clone();
            row = row.child(
                div()
                    .id(gpui::SharedString::from(format!(
                        "brief-cov-{prefix}-{cov_id}"
                    )))
                    .cursor_pointer()
                    .px_2()
                    .py_0p5()
                    .rounded(t_c.small_radius())
                    .bg(t_c.bg_elevated)
                    .border_1()
                    .border_color(t_c.border_subtle)
                    .text_xs()
                    .text_color(t_c.fg_muted)
                    .hover(|s| {
                        s.border_color(t_c.accent)
                            .bg(t_c.accent_soft)
                            .text_color(t_c.accent)
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.open_article_in_reader(cov_id, cx);
                    }))
                    .on_mouse_down(
                        MouseButton::Middle,
                        cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.middle_click_open_article(cov_id, &cov_url, cx);
                        }),
                    )
                    .child(cov.source_name.clone()),
            );
        }
        row = row.child(
            div()
                .id(gpui::SharedString::from(format!(
                    "brief-compare-{prefix}-{}",
                    story.article_id
                )))
                .cursor_pointer()
                .px_2p5()
                .py_0p5()
                .rounded(t.small_radius())
                .bg(t.magenta.opacity(0.16))
                .border_1()
                .border_color(t.magenta.opacity(0.45))
                .text_xs()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(t.magenta)
                .hover(|s| s.bg(t.magenta.opacity(0.26)).border_color(t.magenta))
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.compare_story_coverage(story_for_click.clone(), false, cx);
                }))
                .child(if is_busy {
                    format!("✦ Comparing {source_count} Sources…")
                } else if is_cached {
                    format!("✦ Compare {source_count} Sources · Cached")
                } else {
                    format!("✦ Compare {source_count} Sources")
                }),
        );
        Some(row)
    }
}
