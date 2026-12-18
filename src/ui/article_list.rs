use gpui::{Context, MouseButton, MouseDownEvent, ObjectFit, Window, div, img, prelude::*, px};

use crate::feeds::parse_content_blocks_cached;
use crate::images::peek_cached_cover_accent_hex;
use crate::models::{AiActionKind, Article, ContentBlock, NavTarget, PresentationMode};
use crate::signals::matched_watchlist_topics;
use crate::ui::app::{OmafeedsApp, SettingsTab};
use crate::ui::category_mark::{category_color, category_mark};
use crate::ui::site_mark::render_header_logo;
use crate::ui::layout::{LayoutMetrics, balanced_grid};

impl OmafeedsApp {
    pub fn render_reader_workspace(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        if self.focus_mode {
            return div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h(px(0.0))
                .min_w(px(0.0))
                .child(self.render_article_reader_pane(window, cx));
        }

        let t = self.theme.clone();
        let layout = LayoutMetrics::from_window(window, self.focus_mode);

        let body = match self.view_mode {
            PresentationMode::TitleOnly | PresentationMode::Magazine => {
                let pane_width = match self.view_mode {
                    PresentationMode::TitleOnly => layout.article_list_title_width,
                    _ => layout.article_list_magazine_width,
                };
                div()
                    .flex()
                    .flex_row()
                    .flex_1()
                    .min_h(px(0.0))
                    .min_w(px(0.0))
                    .child(self.render_article_stream_pane(pane_width, cx))
                    .child(self.render_article_reader_pane(window, cx))
                    .into_any_element()
            }
            PresentationMode::Cards => {
                if self.selected_article_id.is_some() {
                    let cols = layout.cards_columns(true);
                    div()
                        .flex()
                        .flex_row()
                        .flex_1()
                        .min_h(px(0.0))
                        .min_w(px(0.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(320.0))
                                .h_full()
                                .border_r_1()
                                .border_color(t.border_subtle)
                                .child(self.render_cards_grid(cols, cx)),
                        )
                        .child(self.render_article_reader_pane(window, cx))
                        .into_any_element()
                } else {
                    let cols = layout.cards_columns(false);
                    self.render_cards_grid(cols, cx).into_any_element()
                }
            }
            PresentationMode::Post => self.render_full_post_stream(cx).into_any_element(),
        };

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .min_w(px(0.0))
            .child(self.render_toolbar(cx))
            .child(body)
    }

    fn render_toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme.clone();
        let view_title = self.nav.title(&self.feeds);
        let unread_in_view = self.articles.iter().filter(|a| !a.is_read).count();

        let mut mode_switcher = div()
            .flex()
            .items_center()
            .p_0p5()
            .rounded(t.small_radius())
            .bg(t.bg_dark)
            .border_1()
            .border_color(t.border_subtle);

        for mode in PresentationMode::all() {
            let active = self.view_mode == mode;
            let t_m = t.clone();
            let glyph = match mode {
                PresentationMode::TitleOnly => "≡",
                PresentationMode::Magazine => "◧",
                PresentationMode::Cards => "⊞",
                PresentationMode::Post => "▤",
            };
            mode_switcher = mode_switcher.child(
                div()
                    .id(gpui::SharedString::from(format!("view-mode-{}", mode.short_label())))
                    .cursor_pointer()
                    .px_2()
                    .py_1()
                    .rounded(t_m.small_radius())
                    .text_xs()
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .bg(if active {
                        t_m.accent
                    } else {
                        gpui::transparent_black()
                    })
                    .text_color(if active {
                        t_m.accent_fg
                    } else {
                        t_m.fg_muted
                    })
                    .hover(|s| {
                        if active {
                            s
                        } else {
                            s.bg(t_m.surface_hover).text_color(t_m.fg_bright)
                        }
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.set_view_mode(mode, cx);
                    }))
                    .child(glyph),
            );
        }

        // Combined segmented filter + sort pill (All | Unread | ↑/↓)
        let filter_sort_pill = div()
            .flex()
            .items_center()
            .p_0p5()
            .gap_0p5()
            .rounded(t.small_radius())
            .bg(t.bg_dark)
            .border_1()
            .border_color(t.border_subtle)
            .child(
                div()
                    .id("toolbar-unread-all")
                    .cursor_pointer()
                    .px_2()
                    .py_1()
                    .rounded(t.small_radius())
                    .text_xs()
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .bg(if !self.unread_only {
                        t.bg_elevated
                    } else {
                        gpui::transparent_black()
                    })
                    .text_color(if !self.unread_only {
                        t.fg_bright
                    } else {
                        t.fg_muted
                    })
                    .hover(|s| s.text_color(t.fg_bright))
                    .on_click(cx.listener(|this, _, _, cx| {
                        if this.unread_only {
                            this.unread_only = false;
                            this.reload_articles(cx);
                        }
                    }))
                    .child("All"),
            )
            .child(
                div()
                    .id("toolbar-unread-toggle")
                    .cursor_pointer()
                    .px_2()
                    .py_1()
                    .rounded(t.small_radius())
                    .text_xs()
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .bg(if self.unread_only {
                        t.accent_soft
                    } else {
                        gpui::transparent_black()
                    })
                    .text_color(if self.unread_only {
                        t.accent
                    } else {
                        t.fg_muted
                    })
                    .hover(|s| s.text_color(t.fg_bright))
                    .on_click(cx.listener(|this, _, _, cx| {
                        if !this.unread_only {
                            this.unread_only = true;
                            this.reload_articles(cx);
                        }
                    }))
                    .child("Unread"),
            )
            .child(div().w(px(1.0)).h(px(14.0)).mx_0p5().bg(t.border_subtle))
            .child(
                div()
                    .id("toolbar-sort-toggle")
                    .cursor_pointer()
                    .px_1p5()
                    .py_1()
                    .rounded(t.small_radius())
                    .text_xs()
                    .text_color(t.fg_muted)
                    .hover(|s| s.bg(t.surface_hover).text_color(t.fg_bright))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.sort_order = this.sort_order.toggle();
                        this.settings.sort_order = this.sort_order;
                        let _ = this.settings.save();
                        this.reload_articles(cx);
                    }))
                    .child(match self.sort_order {
                        crate::models::SortOrder::NewestFirst => "↓ New",
                        crate::models::SortOrder::OldestFirst => "↑ Old",
                    }),
            );

        let reader_shows_focus = matches!(
            self.view_mode,
            PresentationMode::TitleOnly | PresentationMode::Magazine
        ) && self.selected_article_id.is_some();

        div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_3()
            .px_4()
            .py_2()
            .bg(t.chrome_bg())
            .border_b_1()
            .border_color(t.border_subtle)
            // Left: title & quiet inline count
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .min_w(px(0.0))
                    .when_some(
                        match &self.nav {
                            NavTarget::Category(name) if !name.trim().is_empty() => Some(name.clone()),
                            _ => None,
                        },
                        |row, name| row.child(category_mark(&name, &t)),
                    )
                    .child(
                        div()
                            .text_base()
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(t.fg_bright)
                            .truncate()
                            .child(view_title),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(t.fg_subtle)
                            .child(if unread_in_view > 0 {
                                format!("{unread_in_view} unread · {}", self.articles.len())
                            } else {
                                format!("{}", self.articles.len())
                            }),
                    )
                    .when(!self.settings.mute_keywords.is_empty(), |el| {
                        let count = self.settings.mute_keywords.len();
                        el.child(
                            div()
                                .id("toolbar-mute-badge")
                                .cursor_pointer()
                                .text_xs()
                                .px_1p5()
                                .py_0p5()
                                .rounded(t.small_radius())
                                .bg(t.red.opacity(0.12))
                                .text_color(t.red)
                                .hover(|s| s.opacity(0.85))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.open_settings_modal(Some(SettingsTab::Feeds), cx);
                                }))
                                .child(format!("⊘ {count} muted")),
                        )
                    }),
            )
            // Right: search + compact segmented view & filter pills + actions
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .child(div().w(px(196.0)).child(self.search_input.clone()))
                    .child(mode_switcher)
                    .child(filter_sort_pill)
                    .child(
                        div()
                            .id("toolbar-mark-all-read")
                            .cursor_pointer()
                            .px_2p5()
                            .py_1()
                            .rounded(t.small_radius())
                            .border_1()
                            .border_color(t.border_subtle)
                            .bg(t.bg_dark)
                            .text_xs()
                            .text_color(t.fg)
                            .hover(|s| s.bg(t.surface_hover).text_color(t.fg_bright))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.mark_all_current_read(cx);
                            }))
                            .child("✓ Read All"),
                    )
                    .when_some(
                        match &self.nav {
                            NavTarget::Category(cat) => Some(cat.clone()),
                            _ => None,
                        },
                        |el, cat| {
                            el.child(
                                div()
                                    .id("toolbar-brief-category")
                                    .cursor_pointer()
                                    .px_2p5()
                                    .py_1()
                                    .rounded(t.small_radius())
                                    .border_1()
                                    .border_color(t.magenta.opacity(0.45))
                                    .bg(t.magenta.opacity(0.14))
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(t.magenta)
                                    .hover(|s| s.opacity(0.88))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.brief_category(cat.clone(), cx);
                                    }))
                                    .child("✦ Brief"),
                            )
                        },
                    )
                    .when(!reader_shows_focus, |el| {
                        el.child(
                            div()
                                .id("toolbar-focus-toggle")
                                .cursor_pointer()
                                .px_2()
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
                                    t.bg_dark
                                })
                                .text_xs()
                                .text_color(if self.focus_mode {
                                    t.accent
                                } else {
                                    t.fg_muted
                                })
                                .hover(|s| s.bg(t.surface_hover).text_color(t.fg_bright))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.toggle_focus_mode(cx);
                                }))
                                .child("⤢"),
                        )
                    }),
            )
    }

    fn render_article_stream_pane(&self, pane_width: f32, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme.clone();

        let mut list = div()
            .id("article-list-scroll")
            .flex()
            .flex_col()
            .w(px(pane_width))
            .flex_shrink_0()
            .h_full()
            .overflow_y_scroll()
            .track_scroll(&self.list_scroll)
            .bg(t.bg)
            .border_r_1()
            .border_color(t.border_subtle);

        if self.articles.is_empty() {
            list = list.child(self.render_empty_articles_state(cx));
            return list;
        }

        for article in &self.articles {
            let row = match self.view_mode {
                PresentationMode::TitleOnly => self.render_title_only_row(article, cx).into_any_element(),
                _ => self.render_magazine_row(article, cx).into_any_element(),
            };
            list = list.child(row);
        }
        if !self.article_list_end {
            list = list.child(self.render_load_more_row(cx));
        }
        list
    }

    fn render_load_more_row(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme.clone();
        div()
            .id("article-load-more")
            .cursor_pointer()
            .px_4()
            .py_3()
            .text_sm()
            .text_color(t.accent)
            .hover(|style| style.bg(t.surface_hover))
            .on_click(cx.listener(|this, _, _, cx| {
                this.load_more_articles(cx);
            }))
            .child(format!("Load {} more", 250))
    }

    /// Google Reader compact Title-Only list row.
    fn render_title_only_row(&self, article: &Article, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme.clone();
        let selected = self.selected_article_id == Some(article.id);
        let id = article.id;
        let article_for_ctx = article.clone();
        let mid_url = article.url.clone();

        div()
            .id(("title-row", id as usize))
            .cursor_pointer()
            .flex()
            .items_center()
            .gap_2()
            .px_3()
            .py_2()
            .border_b_1()
            .border_color(t.border_subtle)
            .bg(if selected {
                t.selection
            } else {
                gpui::transparent_black()
            })
            .hover(|s| {
                s.bg(if selected {
                    t.selection
                } else {
                    t.surface_hover
                })
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                this.select_article(id, cx);
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    this.open_article_context_menu(ev.position, &article_for_ctx, false, cx);
                }),
            )
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.middle_click_open_article(id, &mid_url, cx);
                }),
            )
            // Unread indicator dot
            .child(
                div()
                    .w(px(7.0))
                    .h(px(7.0))
                    .flex_shrink_0()
                    .rounded(px(99.0))
                    .bg(if article.is_read {
                        gpui::transparent_black()
                    } else {
                        t.accent
                    }),
            )
            // Star button
            .child(
                div()
                    .id(("star-mini", id as usize))
                    .cursor_pointer()
                    .text_xs()
                    .text_color(if article.is_starred {
                        t.yellow
                    } else {
                        t.fg_subtle
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.toggle_star_for(id, cx);
                    }))
                    .child(if article.is_starred { "★" } else { "☆" }),
            )
            .when(!article.feed_category.trim().is_empty(), |row| {
                row.child(category_mark(&article.feed_category, &t))
            })
            .child(self.render_site_mark(article.feed_id, &article.feed_title))
            // Source + Headline
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(px(0.0))
                    .gap_0p5()
                    .child(
                        div()
                            .text_sm()
                            .when(!article.is_read, |d| d.font_weight(gpui::FontWeight::SEMIBOLD).text_color(t.fg_bright))
                            .when(article.is_read, |d| d.text_color(t.fg_muted))
                            .truncate()
                            .child(article.title.clone()),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_xs()
                            .text_color(t.fg_subtle)
                            .child(article.feed_title.clone())
                            .child("·")
                            .child(article.relative_time()),
                    ),
            )
    }

    /// Feedly Magazine Style row: thumbnail + source eyebrow + bold title + excerpt + quick actions.
    fn render_magazine_row(&self, article: &Article, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme.clone();
        let selected = self.selected_article_id == Some(article.id);
        let id = article.id;
        let article_for_ctx = article.clone();
        let mid_url = article.url.clone();
        let watch_tag = matched_watchlist_topics(
            article,
            &self.settings.watchlist_topics,
            &self.settings.mute_keywords,
        )
        .into_iter()
        .next();

        let thumb_path = if self.settings.show_thumbnails {
            article
                .full_image_url
                .as_ref()
                .or(article.image_url.as_ref())
                .and_then(|u| self.image_paths.get(u))
                .and_then(|p| p.clone())
        } else {
            None
        };

        div()
            .id(("mag-row", id as usize))
            .cursor_pointer()
            .relative()
            .flex()
            .flex_row()
            .gap_3()
            .px_3p5()
            .py_3()
            .border_b_1()
            .border_color(t.border_subtle)
            .bg(if selected {
                t.selection
            } else {
                gpui::transparent_black()
            })
            .hover(|s| {
                s.bg(if selected {
                    t.selection
                } else {
                    t.surface_hover
                })
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                this.select_article(id, cx);
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    this.open_article_context_menu(ev.position, &article_for_ctx, false, cx);
                }),
            )
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.middle_click_open_article(id, &mid_url, cx);
                }),
            )
            .when(selected, |el| {
                el.child(
                    div()
                        .absolute()
                        .left_0()
                        .top_0()
                        .bottom_0()
                        .w(px(3.0))
                        .bg(t.accent),
                )
            })
            .when_some(thumb_path, |el, path| {
                el.child(
                    div()
                        .w(px(96.0))
                        .h(px(72.0))
                        .flex_shrink_0()
                        .rounded(t.small_radius())
                        .overflow_hidden()
                        .bg(t.bg_elevated)
                        .child(
                            img(path)
                                .w(px(96.0))
                                .h(px(72.0))
                                .rounded(t.small_radius())
                                .object_fit(ObjectFit::Cover),
                        ),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(px(0.0))
                    .gap_1()
                    // Eyebrow row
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
                                    .gap_1p5()
                                    .min_w(px(0.0))
                                    .when(!article.feed_category.trim().is_empty(), |row| {
                                        row.child(category_mark(&article.feed_category, &t))
                                    })
                                    .child(self.render_site_mark(article.feed_id, &article.feed_title))
                                    .when(!article.is_read, |d| {
                                        d.child(
                                            div()
                                                .w(px(6.0))
                                                .h(px(6.0))
                                                .rounded(px(99.0))
                                                .bg(t.accent),
                                        )
                                    })
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .text_color(t.accent)
                                            .truncate()
                                            .child(article.feed_title.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(t.fg_subtle)
                                            .child(format!("· {}", article.relative_time())),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1p5()
                                    .when_some(watch_tag, |d, topic| {
                                        d.child(
                                            div()
                                                .px_1p5()
                                                .py_0p5()
                                                .rounded(t.small_radius())
                                                .bg(t.yellow.opacity(0.16))
                                                .text_xs()
                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                .text_color(t.yellow)
                                                .child(format!("★ {topic}")),
                                        )
                                    })
                                    .when(article.ai_summary.is_some(), |d| {
                                        d.child(div().text_xs().text_color(t.magenta).child("✦"))
                                    })
                                    .child(
                                        div()
                                            .id(("mag-star", id as usize))
                                            .cursor_pointer()
                                            .text_xs()
                                            .text_color(if article.is_starred {
                                                t.yellow
                                            } else {
                                                t.fg_subtle
                                            })
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.toggle_star_for(id, cx);
                                            }))
                                            .child(if article.is_starred { "★" } else { "☆" }),
                                    ),
                            ),
                    )
                    // Headline
                    .child(
                        div()
                            .text_sm()
                            .line_height(px(19.0))
                            .when(!article.is_read, |d| {
                                d.font_weight(gpui::FontWeight::SEMIBOLD).text_color(t.fg_bright)
                            })
                            .when(article.is_read, |d| d.text_color(t.fg_muted))
                            .child(article.title.clone()),
                    )
                    // Excerpt
                    .child(
                        div()
                            .text_xs()
                            .line_height(px(17.0))
                            .text_color(t.fg_muted)
                            .child(article.excerpt(125)),
                    ),
            )
    }

    /// Feedly Card Style: visual multi-column card grid with hero covers & category badges.
    fn render_cards_grid(&self, columns: usize, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme.clone();
        if self.articles.is_empty() {
            return div()
                .flex_1()
                .h_full()
                .child(self.render_empty_articles_state(cx))
                .into_any_element();
        }

        let mut cards: Vec<gpui::AnyElement> = Vec::with_capacity(self.articles.len());

        for article in self.articles.iter() {
            let id = article.id;
            let selected = self.selected_article_id == Some(id);
            let t_c = t.clone();
            let article_for_ctx = article.clone();
            let mid_url = article.url.clone();
            let card_accent = if article.feed_category.trim().is_empty() {
                t_c.accent
            } else {
                category_color(&article.feed_category, &t_c)
            };
            let thumb_path = if self.settings.show_thumbnails {
                article
                    .full_image_url
                    .as_ref()
                    .or(article.image_url.as_ref())
                    .and_then(|u| self.image_paths.get(u))
                    .and_then(|p| p.clone())
            } else {
                None
            };
            let cover_glow = thumb_path
                .as_deref()
                .and_then(peek_cached_cover_accent_hex)
                .map(|hex| t_c.cover_glow(hex));
            let hover_accent = cover_glow.unwrap_or(card_accent);

            let cover = if let Some(path) = thumb_path {
                div()
                    .w_full()
                    .h(px(148.0))
                    .rounded_t(t_c.inner_radius())
                    .bg(t_c.bg_dark)
                    .overflow_hidden()
                    .child(
                        img(path)
                            .w_full()
                            .h(px(148.0))
                            .rounded_t(t_c.inner_radius())
                            .object_fit(ObjectFit::Cover),
                    )
                    .into_any_element()
            } else {
                // Tasteful typographic editorial banner when an article has no lead image.
                div()
                    .w_full()
                    .h(px(88.0))
                    .px_4()
                    .py_3()
                    .rounded_t(t_c.inner_radius())
                    .bg(card_accent.opacity(if t_c.is_light { 0.14 } else { 0.18 }))
                    .border_b_1()
                    .border_color(card_accent.opacity(0.3))
                    .flex()
                    .flex_col()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .child(category_mark(&article.feed_category, &t_c))
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(card_accent)
                                    .truncate()
                                    .child(article.feed_category.to_uppercase()),
                            ),
                    )
                    .child(
                        div()
                            .text_sm()
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(t_c.fg_bright)
                            .truncate()
                            .child(article.feed_title.clone()),
                    )
                    .into_any_element()
            };

            let card = div()
                .id(("card-item", id as usize))
                .cursor_pointer()
                .flex()
                .flex_col()
                .w_full()
                .h_full()
                .rounded(t_c.radius())
                .overflow_hidden()
                .bg(t_c.bg_dark)
                .border_1()
                .border_color(if selected {
                    hover_accent
                } else {
                    t_c.border_subtle
                })
                .hover(move |s| s.border_color(hover_accent).bg(t_c.bg_elevated))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.select_article(id, cx);
                }))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        this.open_article_context_menu(ev.position, &article_for_ctx, false, cx);
                    }),
                )
                .on_mouse_down(
                    MouseButton::Middle,
                    cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.middle_click_open_article(id, &mid_url, cx);
                    }),
                )
                .child(cover)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .justify_between()
                        .p_3p5()
                        .gap_2()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_1p5()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap_2()
                                        .text_xs()
                                        .text_color(t_c.fg_muted)
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap_1p5()
                                                .min_w(px(0.0))
                                                .flex_1()
                                                .when(!article.feed_category.trim().is_empty(), |row| {
                                                    row.child(category_mark(&article.feed_category, &t_c))
                                                })
                                                .child(self.render_site_mark(
                                                    article.feed_id,
                                                    &article.feed_title,
                                                ))
                                                .child(
                                                    div()
                                                        .truncate()
                                                        .child(article.feed_title.clone()),
                                                ),
                                        )
                                        .child(article.relative_time()),
                                )
                                .child(
                                    div()
                                        .text_sm()
                                        .line_height(px(20.0))
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(if article.is_read {
                                            t_c.fg_muted
                                        } else {
                                            t_c.fg_bright
                                        })
                                        .child(article.title.clone()),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .line_height(px(17.0))
                                        .text_color(t_c.fg_muted)
                                        .child(article.excerpt(140)),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .pt_2()
                                .border_t_1()
                                .border_color(t_c.border_subtle)
                                .text_xs()
                                .text_color(t_c.fg_subtle)
                                .child(format!("{} min read", article.reading_time_minutes()))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .child(
                                            div()
                                                .id(("card-star", id as usize))
                                                .cursor_pointer()
                                                .text_color(if article.is_starred {
                                                    t_c.yellow
                                                } else {
                                                    t_c.fg_subtle
                                                })
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.toggle_star_for(id, cx);
                                                }))
                                                .child(if article.is_starred { "★" } else { "☆" }),
                                        )
                                        .child(
                                            div()
                                                .id(("card-later", id as usize))
                                                .cursor_pointer()
                                                .text_color(if article.is_read_later {
                                                    t_c.accent
                                                } else {
                                                    t_c.fg_subtle
                                                })
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.toggle_read_later_for(id, cx);
                                                }))
                                                .child("⚑"),
                                        ),
                                ),
                        ),
                );

            cards.push(card.into_any_element());
        }

        let grid = div().p_5().w_full().child(balanced_grid(cards, columns, 16.0));

        let mut scroll = div()
            .id("cards-scroll")
            .flex_1()
            .h_full()
            .overflow_y_scroll()
            .track_scroll(&self.list_scroll)
            .child(grid);
        if !self.article_list_end {
            scroll = scroll.child(self.render_load_more_row(cx));
        }
        scroll.into_any_element()
    }

    /// Google Reader Expanded / Full Post Style: complete readable posts streamed inline.
    fn render_full_post_stream(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme.clone();
        if self.articles.is_empty() {
            return div()
                .flex_1()
                .h_full()
                .child(self.render_empty_articles_state(cx))
                .into_any_element();
        }

        let max_w = px(self.settings.reader_max_width);
        let body_size = px(self.settings.reader_font_size);

        let mut stream = div()
            .flex()
            .flex_col()
            .items_center()
            .gap_6()
            .px_6()
            .py_6()
            .w_full();

        for article in self.articles.iter().take(self.article_page_limit) {
            let id = article.id;
            let feed_id = article.feed_id;
            let url = article.url.clone();
            let mid_url = article.url.clone();
            let article_clone = article.clone();
            let article_for_ctx = article.clone();
            let t_p = t.clone();
            let header_logo = self.header_logo(feed_id);
            let blocks = parse_content_blocks_cached(
                id,
                article.effective_content_html(),
                article.effective_content_text(),
                Some(&article.url),
            );
            let total_blocks = blocks.len();

            let mut body_el = div().flex().flex_col().gap_3();
            for (block_idx, block) in blocks.iter().take(24).enumerate() {
                match block {
                    ContentBlock::Heading { text, .. } => {
                        body_el = body_el.child(
                            div()
                                .text_base()
                                .font_weight(gpui::FontWeight::BOLD)
                                .text_color(t_p.fg_bright)
                                .pt_1()
                                .child(text.clone()),
                        );
                    }
                    ContentBlock::Paragraph(text) => {
                        body_el = body_el.child(
                            div()
                                .text_size(body_size)
                                .line_height(px(self.settings.reader_font_size * 1.62))
                                .text_color(t_p.fg)
                                .child(text.clone()),
                        );
                    }
                    ContentBlock::Quote(text) => {
                        body_el = body_el.child(
                            div()
                                .pl_3()
                                .py_1()
                                .border_l_2()
                                .border_color(t_p.accent)
                                .text_sm()
                                .text_color(t_p.fg_muted)
                                .child(text.clone()),
                        );
                    }
                    ContentBlock::Code(text) => {
                        body_el = body_el.child(
                            div()
                                .p_3()
                                .rounded(t_p.radius())
                                .bg(t_p.bg_darker)
                                .border_1()
                                .border_color(t_p.border_subtle)
                                .text_xs()
                                .text_color(t_p.cyan)
                                .child(text.clone()),
                        );
                    }
                    ContentBlock::ListItem(text) => {
                        body_el = body_el.child(
                            div()
                                .flex()
                                .gap_2()
                                .pl_2()
                                .text_size(body_size)
                                .text_color(t_p.fg)
                                .child(div().text_color(t_p.accent).child("•"))
                                .child(div().flex_1().child(text.clone())),
                        );
                    }
                    ContentBlock::Image { url: img_url, .. } => {
                        if self.settings.show_thumbnails
                            && let Some(Some(path)) = self.image_paths.get(img_url)
                        {
                            body_el = body_el.child(
                                img(path.clone())
                                    .w_full()
                                    .max_h(px(340.0))
                                    .rounded(t_p.small_radius())
                                    .object_fit(ObjectFit::Contain),
                            );
                        }
                    }
                    ContentBlock::Video {
                        url: vid_url,
                        title: vid_title,
                        provider,
                        ..
                    } => {
                        let play_url = vid_url.clone();
                        let play_title = vid_title.clone().or_else(|| Some(article.title.clone()));
                        let provider = *provider;
                        let label = format!("▶ Play {} in PiP", provider.label());
                        body_el = body_el.child(
                            div()
                                .id(("post-video-btn", id as usize * 64 + block_idx))
                                .cursor_pointer()
                                .px_3()
                                .py_1p5()
                                .rounded(t_p.small_radius())
                                .bg(t_p.accent_soft)
                                .border_1()
                                .border_color(t_p.accent.opacity(0.4))
                                .text_xs()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(t_p.accent)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.play_video_pip(
                                        play_url.clone(),
                                        play_title.clone(),
                                        provider,
                                        cx,
                                    );
                                }))
                                .child(label),
                        );
                    }
                }
            }
            if total_blocks > 24 {
                body_el = body_el.child(
                    div()
                        .id(("post-read-more", id as usize))
                        .cursor_pointer()
                        .text_xs()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(t_p.accent)
                        .hover(|s| s.text_color(t_p.fg_bright))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.open_article_in_reader(id, cx);
                        }))
                        .child(format!("Continue reading (+{} more blocks) →", total_blocks - 24)),
                );
            }

            let thumb_path = if self.settings.show_thumbnails {
                article
                    .full_image_url
                    .as_ref()
                    .or(article.image_url.as_ref())
                    .and_then(|u| self.image_paths.get(u))
                    .and_then(|p| p.clone())
            } else {
                None
            };

            let post_card = div()
                .id(("post-card", id as usize))
                .cursor_pointer()
                .w_full()
                .max_w(max_w)
                .p_6()
                .rounded(t_p.radius())
                .bg(t_p.bg_dark)
                .border_1()
                .border_color(if self.selected_article_id == Some(id) {
                    t_p.accent
                } else {
                    t_p.border_subtle
                })
                .flex()
                .flex_col()
                .gap_3()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.select_article(id, cx);
                }))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        this.open_article_context_menu(ev.position, &article_for_ctx, false, cx);
                    }),
                )
                .on_mouse_down(
                    MouseButton::Middle,
                    cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.middle_click_open_article(id, &mid_url, cx);
                    }),
                )
                // Header meta
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .text_xs()
                        .text_color(t_p.fg_muted)
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .when(!article.feed_category.trim().is_empty(), |row| {
                                    row.child(category_mark(&article.feed_category, &t_p))
                                })
                                .when_some(header_logo.clone(), |row, logo| {
                                    row.child(render_header_logo(&logo, &t_p))
                                })
                                .when(header_logo.is_none(), |row| {
                                    row.child(self.render_site_mark(feed_id, &article.feed_title))
                                })
                                .child(
                                    div()
                                        .id(("post-feed-link", id as usize))
                                        .cursor_pointer()
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(t_p.accent)
                                        .hover(|s| s.underline())
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.select_nav(NavTarget::Feed(feed_id), cx);
                                        }))
                                        .child(article.feed_title.clone()),
                                )
                                .when_some(article.author.clone(), |d, a| {
                                    d.child(format!("· {a}"))
                                })
                                .child(format!("· {}", article.relative_time())),
                        )
                        .child(format!("{} min read", article.reading_time_minutes())),
                )
                // Title
                .child(
                    div()
                        .text_xl()
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(t_p.fg_bright)
                        .child(article.title.clone()),
                )
                // Optional AI Summary badge inline
                .when_some(article.ai_summary.clone(), |el, summary| {
                    el.child(
                        div()
                            .p_3()
                            .rounded_r(t_p.small_radius())
                            .bg(t_p.accent_soft)
                            .border_l_2()
                            .border_color(t_p.accent)
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(t_p.accent)
                                    .child("✦ AI SUMMARY"),
                            )
                            .child(div().text_sm().text_color(t_p.fg_bright).child(summary)),
                    )
                })
                // Hero image
                .when_some(thumb_path, |el, path| {
                    el.child(
                        div()
                            .w_full()
                            .max_h(px(300.0))
                            .rounded(t_p.radius())
                            .overflow_hidden()
                            .child(
                                img(path)
                                    .w_full()
                                    .max_h(px(300.0))
                                    .rounded(t_p.radius())
                                    .object_fit(ObjectFit::Cover),
                            ),
                    )
                })
                // Body
                .child(body_el)
                // Inline post action bar
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .pt_3()
                        .border_t_1()
                        .border_color(t_p.border_subtle)
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .id(("post-read", id as usize))
                                        .cursor_pointer()
                                        .px_2p5()
                                        .py_1()
                                        .rounded(t_p.small_radius())
                                        .bg(t_p.bg_elevated)
                                        .text_xs()
                                        .text_color(t_p.fg)
                                        .hover(|s| s.bg(t_p.surface_hover))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.toggle_read_for(id, cx);
                                        }))
                                        .child(if article.is_read {
                                            "Mark Unread"
                                        } else {
                                            "Mark Read"
                                        }),
                                )
                                .child(
                                    div()
                                        .id(("post-star", id as usize))
                                        .cursor_pointer()
                                        .px_2p5()
                                        .py_1()
                                        .rounded(t_p.small_radius())
                                        .bg(t_p.bg_elevated)
                                        .text_xs()
                                        .text_color(if article.is_starred {
                                            t_p.yellow
                                        } else {
                                            t_p.fg
                                        })
                                        .hover(|s| s.bg(t_p.surface_hover))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            cx.stop_propagation();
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
                                        .id(("post-ai", id as usize))
                                        .cursor_pointer()
                                        .px_2p5()
                                        .py_1()
                                        .rounded(t_p.small_radius())
                                        .bg(t_p.accent_soft)
                                        .text_xs()
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .text_color(t_p.accent)
                                        .hover(|s| s.opacity(0.85))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.run_ai_on_article(
                                                article_clone.clone(),
                                                AiActionKind::Summarize,
                                                cx,
                                            );
                                        }))
                                        .child("✦ AI Summary"),
                                ),
                        )
                        .child(
                            div()
                                .id(("post-open", id as usize))
                                .cursor_pointer()
                                .px_2p5()
                                .py_1()
                                .rounded(t_p.small_radius())
                                .bg(t_p.bg_elevated)
                                .text_xs()
                                .text_color(t_p.fg)
                                .hover(|s| s.bg(t_p.surface_hover).text_color(t_p.fg_bright))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.open_article_in_browser(&url, cx);
                                }))
                                .child("Open Original ↗"),
                        ),
                );

            stream = stream.child(post_card);
        }
        if !self.article_list_end {
            stream = stream.child(self.render_load_more_row(cx));
        }

        div()
            .id("post-stream-scroll")
            .flex_1()
            .h_full()
            .overflow_y_scroll()
            .track_scroll(&self.list_scroll)
            .child(stream)
            .into_any_element()
    }

    fn render_empty_articles_state(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme.clone();
        div()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_3()
            .p_10()
            .h_full()
            .child(div().text_2xl().text_color(t.fg_subtle).child("◎"))
            .child(
                div()
                    .text_base()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(t.fg_bright)
                    .child(if self.refreshing {
                        "Fetching fresh stories…"
                    } else if !self.search_query.is_empty() {
                        "No articles match your search"
                    } else if self.unread_only || self.nav == NavTarget::Unread {
                        "Inbox zero — all caught up!"
                    } else {
                        "No articles yet"
                    }),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(t.fg_muted)
                    .child("Press R to sync feeds or explore Discover & Catalog to add new sources."),
            )
            .child(
                div()
                    .flex()
                    .gap_2()
                    .pt_2()
                    .child(
                        div()
                            .id("empty-refresh")
                            .cursor_pointer()
                            .px_3()
                            .py_1p5()
                            .rounded(t.small_radius())
                            .bg(t.accent)
                            .text_xs()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.accent_fg)
                            .on_click(cx.listener(|this, _, _, cx| this.refresh_all_feeds(cx)))
                            .child("↻ Sync Feeds"),
                    )
                    .child(
                        div()
                            .id("empty-discover")
                            .cursor_pointer()
                            .px_3()
                            .py_1p5()
                            .rounded(t.small_radius())
                            .bg(t.bg_elevated)
                            .border_1()
                            .border_color(t.border_subtle)
                            .text_xs()
                            .text_color(t.fg)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.select_nav(NavTarget::Discover, cx);
                            }))
                            .child("◎ Discover Catalog"),
                    ),
            )
    }
}
