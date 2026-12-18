use gpui::{Context, ObjectFit, div, img, prelude::*, px, relative};

use crate::images::peek_cached_cover_accent_hex;
use crate::models::AiActionKind;
use crate::ui::app::OmafeedsApp;
use crate::ui::category_mark::{category_color, category_mark, category_soft};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TriageDecision {
    Archived,
    SavedLater,
    Starred,
    Skipped,
}

#[derive(Debug, Clone)]
pub struct TriageHistoryEntry {
    pub article_id: i64,
    pub decision: TriageDecision,
    pub prev_is_read: bool,
    pub prev_is_starred: bool,
    pub prev_is_read_later: bool,
}

/// Keyboard-driven catch-up session ("Morning Triage Deck").
#[derive(Debug, Clone)]
pub struct TriageSession {
    pub queue: Vec<i64>,
    pub index: usize,
    pub cleared: usize,
    pub saved_later: usize,
    pub starred: usize,
    pub skipped: usize,
    pub history: Vec<TriageHistoryEntry>,
}

impl TriageSession {
    pub fn new(article_ids: Vec<i64>) -> Self {
        Self {
            queue: article_ids,
            index: 0,
            cleared: 0,
            saved_later: 0,
            starred: 0,
            skipped: 0,
            history: Vec::new(),
        }
    }

    pub fn current_article_id(&self) -> Option<i64> {
        self.queue.get(self.index).copied()
    }

    pub fn is_complete(&self) -> bool {
        self.index >= self.queue.len()
    }

    pub fn total(&self) -> usize {
        self.queue.len()
    }

    pub fn progress_ratio(&self) -> f32 {
        if self.queue.is_empty() {
            return 1.0;
        }
        (self.index.min(self.queue.len()) as f32 / self.queue.len() as f32).clamp(0.0, 1.0)
    }

    pub fn record(&mut self, decision: TriageDecision) -> Option<i64> {
        self.record_with_prev(decision, false, false, false)
    }

    pub fn record_with_prev(
        &mut self,
        decision: TriageDecision,
        prev_is_read: bool,
        prev_is_starred: bool,
        prev_is_read_later: bool,
    ) -> Option<i64> {
        let id = self.current_article_id()?;
        match decision {
            TriageDecision::Archived => self.cleared += 1,
            TriageDecision::SavedLater => self.saved_later += 1,
            TriageDecision::Starred => self.starred += 1,
            TriageDecision::Skipped => self.skipped += 1,
        }
        self.history.push(TriageHistoryEntry {
            article_id: id,
            decision,
            prev_is_read,
            prev_is_starred,
            prev_is_read_later,
        });
        self.index += 1;
        Some(id)
    }

    pub fn undo(&mut self) -> Option<TriageHistoryEntry> {
        let last = self.history.pop()?;
        if self.index > 0 {
            self.index -= 1;
        }
        match last.decision {
            TriageDecision::Archived => self.cleared = self.cleared.saturating_sub(1),
            TriageDecision::SavedLater => self.saved_later = self.saved_later.saturating_sub(1),
            TriageDecision::Starred => self.starred = self.starred.saturating_sub(1),
            TriageDecision::Skipped => self.skipped = self.skipped.saturating_sub(1),
        }
        Some(last)
    }
}

impl OmafeedsApp {
    pub fn render_triage_overlay(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let session = self.triage.as_ref()?;
        let t = self.theme.clone();
        let total = session.total();
        let progress = session.progress_ratio();

        let body = if let Some(article_id) = session.current_article_id() {
            if let Some(article) = self.find_article_anywhere(article_id) {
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
                let card_accent = glow.unwrap_or(t.accent);
                let url_open = article.url.clone();

                div()
                    .w(px(680.0))
                    .max_w_full()
                    .max_h_full()
                    .rounded(t.radius())
                    .bg(t.modal_bg())
                    .border_1()
                    .border_color(glow.map(|c| c.opacity(0.55)).unwrap_or(t.glass_border()))
                    .shadow_lg()
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .w_full()
                            .h(px(4.0))
                            .rounded_t(t.inner_radius())
                            .bg(card_accent),
                    )
                    .when_some(hero_path, |el, path| {
                        el.child(
                            div()
                                .w_full()
                                .h(px(230.0))
                                .bg(t.bg_dark)
                                .overflow_hidden()
                                .child(
                                    img(path)
                                        .w_full()
                                        .h(px(230.0))
                                        .object_fit(ObjectFit::Cover),
                                ),
                        )
                    })
                    .child(
                        div()
                            .id("triage-card-body-scroll")
                            .flex_1()
                            .min_h(px(0.0))
                            .overflow_y_scroll()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .p_6()
                            .when_some(glow, |el, g| {
                                el.bg(g.opacity(if t.is_light { 0.04 } else { 0.06 }))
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
                                            .gap_2()
                                            .text_xs()
                                            .child(self.render_site_mark(
                                                article.feed_id,
                                                &article.feed_title,
                                            ))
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
                                                        .bg(category_soft(
                                                            &article.feed_category,
                                                            &t,
                                                        ))
                                                        .text_color(category_color(
                                                            &article.feed_category,
                                                            &t,
                                                        ))
                                                        .child(category_mark(
                                                            &article.feed_category,
                                                            &t,
                                                        ))
                                                        .child(article.feed_category.clone()),
                                                )
                                            }),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(t.fg_subtle)
                                            .child(format!(
                                                "{} · {} min read",
                                                article.relative_time(),
                                                article.reading_time_minutes()
                                            )),
                                    ),
                            )
                            .child(
                                div()
                                    .text_2xl()
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .line_height(px(32.0))
                                    .text_color(t.fg_bright)
                                    .child(article.title.clone()),
                            )
                            .when_some(self.ai_busy.clone(), |el, msg| {
                                el.child(
                                    div()
                                        .px_3()
                                        .py_2()
                                        .rounded(t.small_radius())
                                        .bg(t.magenta.opacity(0.14))
                                        .border_1()
                                        .border_color(t.magenta.opacity(0.35))
                                        .text_xs()
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .text_color(t.magenta)
                                        .child(format!("✦ {msg}")),
                                )
                            })
                            .when_some(article.ai_summary.clone(), |el, summary| {
                                el.child(
                                    div()
                                        .p_3()
                                        .rounded(t.small_radius())
                                        .bg(t.accent_soft)
                                        .border_l_2()
                                        .border_color(t.accent)
                                        .text_sm()
                                        .line_height(px(20.0))
                                        .text_color(t.fg_bright)
                                        .child(format!("✦ {summary}")),
                                )
                            })
                            .when(article.ai_summary.is_none(), |el| {
                                el.child(
                                    div()
                                        .text_sm()
                                        .line_height(px(22.0))
                                        .text_color(t.fg_muted)
                                        .child(article.excerpt(320)),
                                )
                            }),
                    )
                    // Action strip
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .px_5()
                            .py_3p5()
                            .rounded_b(t.inner_radius())
                            .bg(t.chrome_bg())
                            .border_t_1()
                            .border_color(t.border_subtle)
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1p5()
                                    .child(triage_btn(
                                        "triage-archive",
                                        "✓ Archive",
                                        "E",
                                        true,
                                        &t,
                                        cx,
                                        |this, cx| this.triage_decide(TriageDecision::Archived, cx),
                                    ))
                                    .child(triage_btn(
                                        "triage-later",
                                        "⚑ Read Later",
                                        "L",
                                        false,
                                        &t,
                                        cx,
                                        |this, cx| {
                                            this.triage_decide(TriageDecision::SavedLater, cx)
                                        },
                                    ))
                                    .child(triage_btn(
                                        "triage-star",
                                        "★ Star",
                                        "S",
                                        false,
                                        &t,
                                        cx,
                                        |this, cx| this.triage_decide(TriageDecision::Starred, cx),
                                    ))
                                    .child(triage_btn(
                                        "triage-skip",
                                        "Skip →",
                                        "Space",
                                        false,
                                        &t,
                                        cx,
                                        |this, cx| this.triage_decide(TriageDecision::Skipped, cx),
                                    )),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1p5()
                                    .child(triage_btn(
                                        "triage-ai",
                                        "✦ TL;DR",
                                        "I",
                                        false,
                                        &t,
                                        cx,
                                        move |this, cx| {
                                            this.run_ai_action_for(
                                                article_id,
                                                AiActionKind::Summarize,
                                                cx,
                                            );
                                        },
                                    ))
                                    .child(triage_btn(
                                        "triage-read-now",
                                        "Read",
                                        "Enter",
                                        false,
                                        &t,
                                        cx,
                                        move |this, cx| {
                                            this.triage = None;
                                            this.open_article_in_reader(article_id, cx);
                                        },
                                    ))
                                    .when(!url_open.is_empty(), |row| {
                                        row.child(triage_btn(
                                            "triage-browser",
                                            "↗",
                                            "V",
                                            false,
                                            &t,
                                            cx,
                                            move |this, cx| {
                                                this.open_article_in_browser(&url_open, cx);
                                            },
                                        ))
                                    }),
                            ),
                    )
                    .into_any_element()
            } else {
                // Article vanished mid-session (e.g. feed deleted); offer a clean skip instead of a blank box.
                div()
                    .w(px(480.0))
                    .max_w_full()
                    .p_6()
                    .rounded(t.radius())
                    .bg(t.modal_bg())
                    .border_1()
                    .border_color(t.glass_border())
                    .shadow_lg()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.fg_bright)
                            .child("This story is no longer in your library."),
                    )
                    .child(triage_btn(
                        "triage-skip-missing",
                        "Skip to Next",
                        "Space",
                        true,
                        &t,
                        cx,
                        |this, cx| this.triage_decide(TriageDecision::Skipped, cx),
                    ))
                    .into_any_element()
            }
        } else {
            // Caught-up completion summary card
            div()
                .w(px(500.0))
                .max_w_full()
                .p_8()
                .rounded(t.radius())
                .bg(t.modal_bg())
                .border_1()
                .border_color(t.accent.opacity(0.45))
                .shadow_lg()
                .flex()
                .flex_col()
                .items_center()
                .gap_4()
                .child(div().text_3xl().text_color(t.green).child("✦"))
                .child(
                    div()
                        .text_xl()
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(t.fg_bright)
                        .child(if total == 0 {
                            "Inbox Zero — No Unread Stories"
                        } else {
                            "Morning Triage Complete"
                        }),
                )
                .child(
                    div()
                        .text_sm()
                        .text_color(t.fg_muted)
                        .child(format!(
                            "{} cleared · {} saved for later · {} starred · {} skipped",
                            session.cleared, session.saved_later, session.starred, session.skipped
                        )),
                )
                .child(
                    div()
                        .id("triage-done-close")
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
                            this.triage = None;
                            cx.notify();
                        }))
                        .child("Back to Omafeeds"),
                )
                .into_any_element()
        };

        let header = div()
            .w(px(680.0))
            .max_w_full()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(t.fg_bright)
                                    .child("⚡ Morning Triage"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(t.fg_muted)
                                    .child(if total == 0 {
                                        "0 unread".into()
                                    } else {
                                        format!(
                                            "{} of {} · {} cleared · {} saved",
                                            (session.index + 1).min(total),
                                            total,
                                            session.cleared,
                                            session.saved_later + session.starred
                                        )
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .when(!session.history.is_empty(), |row| {
                                row.child(triage_btn(
                                    "triage-undo",
                                    "↶ Undo",
                                    "U",
                                    false,
                                    &t,
                                    cx,
                                    |this, cx| this.triage_undo(cx),
                                ))
                            })
                            .child(
                                div()
                                    .id("triage-close")
                                    .cursor_pointer()
                                    .px_2()
                                    .py_1()
                                    .rounded(t.small_radius())
                                    .bg(t.bg_elevated)
                                    .text_xs()
                                    .text_color(t.fg_muted)
                                    .hover(|s| s.bg(t.surface_hover).text_color(t.fg_bright))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.triage = None;
                                        cx.notify();
                                    }))
                                    .child("Esc · Close"),
                            ),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .h(px(4.0))
                    .rounded(t.micro_radius())
                    .bg(t.bg_elevated)
                    .child(
                        div()
                            .h(px(4.0))
                            .w(relative(progress))
                            .rounded(t.micro_radius())
                            .bg(t.accent),
                    ),
            );

        Some(
            div()
                .id("triage-backdrop")
                .absolute()
                .inset_0()
                .bg(gpui::black().opacity(0.62))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_4()
                .p_6()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.triage = None;
                    cx.notify();
                }))
                .child(
                    div()
                        .id("triage-header-wrap")
                        .on_click(|_, _, cx| cx.stop_propagation())
                        .child(header),
                )
                .child(
                    div()
                        .id("triage-body-wrap")
                        .on_click(|_, _, cx| cx.stop_propagation())
                        .child(body),
                )
                .into_any_element(),
        )
    }
}

fn triage_btn(
    id: &'static str,
    label: &'static str,
    key_hint: &'static str,
    primary: bool,
    theme: &crate::theme::OmarchyTheme,
    cx: &mut Context<OmafeedsApp>,
    action: impl Fn(&mut OmafeedsApp, &mut Context<OmafeedsApp>) + 'static,
) -> impl IntoElement {
    let t = theme.clone();
    div()
        .id(id)
        .cursor_pointer()
        .flex()
        .items_center()
        .gap_1p5()
        .px_2p5()
        .py_1()
        .rounded(t.small_radius())
        .bg(if primary { t.accent } else { t.bg_elevated })
        .border_1()
        .border_color(if primary {
            t.accent
        } else {
            t.border_subtle
        })
        .text_xs()
        .font_weight(gpui::FontWeight::MEDIUM)
        .text_color(if primary { t.accent_fg } else { t.fg_bright })
        .hover(move |s| {
            if primary {
                s.opacity(0.9)
            } else {
                s.bg(t.surface_hover)
            }
        })
        .on_click(cx.listener(move |this, _, _, cx| {
            action(this, cx);
        }))
        .child(label)
        .child(
            div()
                .px_1()
                .rounded(t.micro_radius())
                .bg(if primary {
                    t.accent_fg.opacity(0.18)
                } else {
                    t.bg_dark
                })
                .font_family(t.mono_font.clone())
                .text_xs()
                .text_color(if primary { t.accent_fg } else { t.fg_subtle })
                .child(key_hint),
        )
}
