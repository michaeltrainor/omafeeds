use gpui::{Context, ObjectFit, div, img, prelude::*, px};

use crate::feeds::parse_content_blocks_cached;
use crate::images::peek_cached_cover_accent_hex;
use crate::models::{AiActionKind, ContentBlock};
use crate::ui::app::OmafeedsApp;
use crate::ui::category_mark::{category_color, category_mark, category_soft};

impl OmafeedsApp {
    /// Renders a sleek right-side Quick-Peek slide-over drawer over the current view
    /// without losing scroll position on Daily Brief, Storylines, or article lists.
    pub fn render_quick_peek_overlay(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let article_id = self.quick_peek_article_id?;
        let article = self.find_article_anywhere(article_id)?;
        let t = self.theme.clone();

        let hero_url = article.full_image_url.as_ref().or(article.image_url.as_ref());
        let hero_path = if self.settings.show_thumbnails {
            hero_url
                .and_then(|u| self.image_paths.get(u))
                .and_then(|p| p.clone())
        } else {
            None
        };
        let glow = hero_path
            .as_deref()
            .and_then(peek_cached_cover_accent_hex)
            .map(|hex| t.cover_glow(hex));
        let accent = glow.unwrap_or(t.accent);

        let body_html = article
            .full_content_html
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&article.content_html);
        let body_text = article
            .full_content_text
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&article.content_text);
        let blocks =
            parse_content_blocks_cached(article_id, body_html, body_text, Some(&article.url));

        let mut preview_paras = div().flex().flex_col().gap_3();
        let mut shown = 0usize;
        for block in blocks.iter() {
            if shown >= 5 {
                break;
            }
            match block {
                ContentBlock::Paragraph(p) => {
                    preview_paras = preview_paras.child(
                        div()
                            .text_sm()
                            .line_height(px(22.0))
                            .text_color(t.fg)
                            .child(p.clone()),
                    );
                    shown += 1;
                }
                ContentBlock::Quote(q) => {
                    preview_paras = preview_paras.child(
                        div()
                            .pl_3()
                            .py_1p5()
                            .border_l_2()
                            .border_color(accent)
                            .bg(t.bg_dark)
                            .rounded_r(t.small_radius())
                            .text_sm()
                            .line_height(px(21.0))
                            .text_color(t.fg_muted)
                            .child(q.clone()),
                    );
                    shown += 1;
                }
                ContentBlock::ListItem(item) => {
                    preview_paras = preview_paras.child(
                        div()
                            .flex()
                            .gap_2()
                            .text_sm()
                            .line_height(px(21.0))
                            .text_color(t.fg)
                            .child(div().text_color(accent).child("•"))
                            .child(div().flex_1().child(item.clone())),
                    );
                    shown += 1;
                }
                ContentBlock::Heading { text, .. } => {
                    preview_paras = preview_paras.child(
                        div()
                            .text_sm()
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(t.fg_bright)
                            .child(text.clone()),
                    );
                    shown += 1;
                }
                _ => {}
            }
        }
        if shown == 0 {
            preview_paras = preview_paras.child(
                div()
                    .text_sm()
                    .line_height(px(22.0))
                    .text_color(t.fg_muted)
                    .child(article.excerpt(420)),
            );
        }

        let url_open = article.url.clone();
        let is_starred = article.is_starred;
        let is_read_later = article.is_read_later;
        let is_read = article.is_read;

        let drawer = div()
            .id("quick-peek-drawer")
            .on_click(|_, _, cx| cx.stop_propagation())
            .w(px(520.0))
            .max_w_full()
            .h_full()
            .bg(t.modal_bg())
            .border_l_1()
            .border_color(t.glass_border())
            .shadow_lg()
            .flex()
            .flex_col()
            // Top cover-tinted accent strip
            .child(div().w_full().h(px(3.0)).bg(accent))
            // Drawer header bar
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .px_4()
                    .py_3()
                    .border_b_1()
                    .border_color(t.border_subtle)
                    .bg(t.chrome_bg())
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
                                    .bg(accent.opacity(0.16))
                                    .text_color(accent)
                                    .child("QUICK PEEK"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(t.fg_subtle)
                                    .child(format!("{} min read", article.reading_time_minutes())),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .child(
                                div()
                                    .id("peek-open-full")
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
                                        this.quick_peek_article_id = None;
                                        this.open_article_in_reader(article_id, cx);
                                    }))
                                    .child("Open Full →"),
                            )
                            .child(
                                div()
                                    .id("peek-close")
                                    .cursor_pointer()
                                    .px_1p5()
                                    .py_0p5()
                                    .rounded(t.small_radius())
                                    .text_sm()
                                    .text_color(t.fg_muted)
                                    .hover(|s| s.bg(t.surface_hover).text_color(t.fg_bright))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.quick_peek_article_id = None;
                                        cx.notify();
                                    }))
                                    .child("✕"),
                            ),
                    ),
            )
            // Scrollable preview body
            .child(
                div()
                    .id("quick-peek-scroll")
                    .flex_1()
                    .min_h(px(0.0))
                    .overflow_y_scroll()
                    .track_scroll(&self.quick_peek_scroll)
                    .px_5()
                    .py_4()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .when_some(hero_path, |el, path| {
                        el.child(
                            div()
                                .w_full()
                                .h(px(210.0))
                                .rounded(t.radius())
                                .overflow_hidden()
                                .border_1()
                                .border_color(glow.map(|c| c.opacity(0.5)).unwrap_or(t.border_subtle))
                                .bg(t.bg_dark)
                                .child(
                                    img(path)
                                        .w_full()
                                        .h(px(210.0))
                                        .rounded(t.inner_radius())
                                        .object_fit(ObjectFit::Cover),
                                ),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .text_xs()
                            .child(self.render_site_mark(article.feed_id, &article.feed_title))
                            .child(
                                div()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.accent)
                                    .child(article.feed_title.clone()),
                            )
                            .when(!article.feed_category.trim().is_empty(), |row| {
                                row.child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .px_1p5()
                                        .py_0p5()
                                        .rounded(t.small_radius())
                                        .bg(category_soft(&article.feed_category, &t))
                                        .text_color(category_color(&article.feed_category, &t))
                                        .child(category_mark(&article.feed_category, &t))
                                        .child(article.feed_category.clone()),
                                )
                            })
                            .child(
                                div()
                                    .text_color(t.fg_subtle)
                                    .child(format!("· {}", article.relative_time())),
                            ),
                    )
                    .child(
                        div()
                            .text_xl()
                            .font_weight(gpui::FontWeight::BOLD)
                            .line_height(px(28.0))
                            .text_color(t.fg_bright)
                            .child(article.title.clone()),
                    )
                    .when_some(article.ai_summary.clone(), |el, summary| {
                        el.child(
                            div()
                                .p_3p5()
                                .rounded(t.radius())
                                .bg(t.accent_soft)
                                .border_1()
                                .border_color(t.accent.opacity(0.4))
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    div()
                                        .text_xs()
                                        .font_weight(gpui::FontWeight::BOLD)
                                        .text_color(t.accent)
                                        .child("✦ AI SUMMARY"),
                                )
                                .child(
                                    div()
                                        .text_sm()
                                        .line_height(px(20.0))
                                        .text_color(t.fg_bright)
                                        .child(summary),
                                ),
                        )
                    })
                    .child(preview_paras),
            )
            // Bottom quick-actions bar
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .px_4()
                    .py_3()
                    .border_t_1()
                    .border_color(t.border_subtle)
                    .bg(t.chrome_bg())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .child(peek_action_btn(
                                "peek-toggle-read",
                                if is_read { "Mark Unread" } else { "✓ Mark Read" },
                                !is_read,
                                &t,
                                cx,
                                move |this, cx| {
                                    this.toggle_read_for(article_id, cx);
                                },
                            ))
                            .child(peek_action_btn(
                                "peek-toggle-star",
                                if is_starred { "★ Starred" } else { "☆ Star" },
                                is_starred,
                                &t,
                                cx,
                                move |this, cx| {
                                    this.toggle_star_for(article_id, cx);
                                },
                            ))
                            .child(peek_action_btn(
                                "peek-toggle-later",
                                if is_read_later { "⚑ Saved" } else { "⚑ Later" },
                                is_read_later,
                                &t,
                                cx,
                                move |this, cx| {
                                    this.toggle_read_later_for(article_id, cx);
                                },
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .child(peek_action_btn(
                                "peek-ai-summary",
                                "✦ Summarize",
                                false,
                                &t,
                                cx,
                                move |this, cx| {
                                    this.run_ai_action_for(article_id, AiActionKind::Summarize, cx);
                                },
                            ))
                            .child(peek_action_btn(
                                "peek-send-research",
                                "✶ Research",
                                false,
                                &t,
                                cx,
                                move |this, cx| {
                                    this.quick_peek_article_id = None;
                                    this.send_article_to_research(article_id, cx);
                                },
                            ))
                            .when(!url_open.is_empty(), |row| {
                                row.child(peek_action_btn(
                                    "peek-browser",
                                    "↗ Browser",
                                    false,
                                    &t,
                                    cx,
                                    move |this, cx| {
                                        this.open_article_in_browser(&url_open, cx);
                                    },
                                ))
                            }),
                    ),
            );

        Some(
            div()
                .id("quick-peek-backdrop")
                .absolute()
                .inset_0()
                .bg(gpui::black().opacity(0.42))
                .flex()
                .justify_end()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.quick_peek_article_id = None;
                    cx.notify();
                }))
                .child(drawer)
                .into_any_element(),
        )
    }
}

fn peek_action_btn(
    id: &'static str,
    label: &'static str,
    highlighted: bool,
    theme: &crate::theme::OmarchyTheme,
    cx: &mut Context<OmafeedsApp>,
    action: impl Fn(&mut OmafeedsApp, &mut Context<OmafeedsApp>) + 'static,
) -> impl IntoElement {
    let t = theme.clone();
    div()
        .id(id)
        .cursor_pointer()
        .px_2p5()
        .py_1()
        .rounded(t.small_radius())
        .bg(if highlighted {
            t.accent_soft
        } else {
            t.bg_elevated
        })
        .border_1()
        .border_color(if highlighted {
            t.accent.opacity(0.55)
        } else {
            t.border_subtle
        })
        .text_xs()
        .font_weight(gpui::FontWeight::MEDIUM)
        .text_color(if highlighted { t.accent } else { t.fg })
        .hover(move |s| s.bg(t.surface_hover).text_color(t.fg_bright))
        .on_click(cx.listener(move |this, _, _, cx| {
            action(this, cx);
        }))
        .child(label)
}
