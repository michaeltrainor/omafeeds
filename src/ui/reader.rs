use gpui::{Context, ObjectFit, Window, div, img, prelude::*, px};

use crate::feeds::parse_content_blocks;
use crate::models::{AiActionKind, ContentBlock, PresentationMode};
use crate::ui::app::OmafeedApp;

impl OmafeedApp {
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
                        .child("J / K navigate · M read · S star · I AI summary · ? shortcuts"),
                )
                .into_any_element();
        };

        let id = article.id;
        let url = article.url.clone();
        let blocks = parse_content_blocks(
            &article.content_html,
            &article.content_text,
            Some(&article.url),
        );
        let hero_path = if self.settings.show_thumbnails {
            article
                .image_url
                .as_ref()
                .and_then(|u| self.image_paths.get(u))
                .and_then(|p| p.clone())
        } else {
            None
        };

        let active_agent = self.active_agent_label();
        let body_size = px(self.settings.reader_font_size);
        let body_leading = px(self.settings.reader_font_size * 1.65);

        let mut content_col = div().flex().flex_col().gap_3p5();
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
                        && Some(&img_url) != article.image_url.as_ref()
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
            }
        }

        // Ephemeral AI result (Critique / Ask) only shown for the matching article.
        let show_ephemeral = self.ai_ephemeral_article_id == Some(id)
            && self.ai_ephemeral_output.is_some();

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(340.0))
            .h_full()
            .bg(t.bg)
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
                                            .px_2()
                                            .py_0p5()
                                            .rounded(t.small_radius())
                                            .bg(t.accent_soft)
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(t.accent)
                                            .child(article.feed_title.clone()),
                                    )
                                    .child(article.feed_category.clone())
                                    .when_some(article.author.clone(), |d, a| {
                                        d.child(format!("· By {a}"))
                                    })
                                    .child(format!("· {}", article.published_at.format("%b %d, %Y · %H:%M")))
                                    .child(format!("· {} min read", article.reading_time_minutes())),
                            )
                            // Article Title
                            .child(
                                div()
                                    .text_2xl()
                                    .line_height(px(34.0))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(t.fg_bright)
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
                            .child(div().h(px(32.0))),
                    ),
            )
            .into_any_element()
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
            .w(px(260.0))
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
                    .child("BRIEFING HISTORY"),
            );

        for digest in &self.digests {
            let d_id = digest.id;
            let active = selected_digest.is_some_and(|s| s.id == d_id);
            let t_d = t.clone();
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
                        this.selected_digest_id = Some(d_id);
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
                            .child(format!("via {}", digest.agent_name)),
                    ),
            );
        }

        let content_pane = if let Some(digest) = selected_digest {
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
                        .text_lg()
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(t.fg_bright)
                        .child("Your AI Daily Briefing"),
                )
                .child(
                    div()
                        .text_sm()
                        .text_color(t.fg_muted)
                        .child(format!(
                            "Synthesize your unread stories into a structured editorial briefing using Omarchy agent '{active_agent}'."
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
                            "Generating Briefing…"
                        } else {
                            "✦ Generate Briefing Now"
                        }),
                )
                .into_any_element()
        };

        div()
            .flex()
            .flex_col()
            .flex_1()
            .h_full()
            // Top bar
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px_5()
                    .py_3()
                    .border_b_1()
                    .border_color(t.border_subtle)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(div().text_base().font_weight(gpui::FontWeight::BOLD).text_color(t.fg_bright).child("✦ AI Daily Briefing"))
                            .child(
                                div()
                                    .text_xs()
                                    .px_2()
                                    .py_0p5()
                                    .rounded(t.small_radius())
                                    .bg(t.bg_elevated)
                                    .text_color(t.fg_muted)
                                    .child(format!("Agent: {active_agent}")),
                            ),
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
                                "✦ Generating…"
                            } else {
                                "✦ Generate New Briefing"
                            }),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_1()
                    .min_h(px(0.0))
                    .when(!self.digests.is_empty(), |el| el.child(history_col))
                    .child(content_pane),
            )
    }
}
