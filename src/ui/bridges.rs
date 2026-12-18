use gpui::{AnyElement, Context, Hsla, div, prelude::*, px};

use crate::bridges::{BridgeRelationship, CrossFeedSense};
use crate::models::BriefWindow;
use crate::theme::OmarchyTheme;
use crate::ui::app::OmafeedsApp;
use crate::ui::category_mark::{category_color, category_mark};
use crate::ui::layout::balanced_grid;

impl OmafeedsApp {
    fn sense_window_prefix(window: BriefWindow) -> String {
        format!("bridges:{}:", window.as_db_str())
    }

    fn cached_sense(&self, window: BriefWindow) -> Option<&CrossFeedSense> {
        let prefix = Self::sense_window_prefix(window);
        self.sense_cache
            .values()
            .filter(|sense| sense.cache_key.starts_with(&prefix))
            .max_by_key(|sense| sense.generated_at)
    }

    fn sense_busy_for(&self, window: BriefWindow) -> bool {
        let prefix = Self::sense_window_prefix(window);
        self.sense_busy_key
            .as_deref()
            .is_some_and(|key| key.starts_with(&prefix))
    }

    pub fn render_find_connections_button(
        &self,
        window: BriefWindow,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = self.theme.clone();
        let busy = self.sense_busy_for(window);
        let has_cache = self.cached_sense(window).is_some();
        let label = if busy {
            "✦ Finding connections…"
        } else {
            "✦ Find Connections"
        };

        let mut row = div().flex().items_center().gap_1p5().child(
            div()
                .id("find-connections-btn")
                .cursor_pointer()
                .px_2p5()
                .py_1()
                .rounded(t.small_radius())
                .bg(t.accent)
                .text_xs()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(t.accent_fg)
                .when(busy, |el| el.opacity(0.7))
                .hover(|style| if busy { style } else { style.opacity(0.88) })
                .on_click(cx.listener(move |this, _, _, cx| {
                    if this.sense_busy_for(window) {
                        return;
                    }
                    this.find_connections(window, false, cx);
                }))
                .child(label),
        );

        if has_cache && !busy {
            let t_refresh = t.clone();
            row = row.child(
                div()
                    .id("refresh-connections-btn")
                    .cursor_pointer()
                    .px_2()
                    .py_1()
                    .rounded(t_refresh.small_radius())
                    .bg(t_refresh.bg_elevated)
                    .border_1()
                    .border_color(t_refresh.border_subtle)
                    .text_xs()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(t_refresh.fg_muted)
                    .hover(|style| {
                        style
                            .text_color(t_refresh.fg_bright)
                            .border_color(t_refresh.accent)
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.find_connections(window, true, cx);
                    }))
                    .child("↻"),
            );
        }

        row.into_any_element()
    }

    /// Sense-making bands for the Daily front page. Returns nothing until a cached
    /// result or an error exists, so an idle front page keeps its current layout.
    pub fn render_cross_feed_bands(
        &self,
        window: BriefWindow,
        content_w: f32,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let sense = self.cached_sense(window).cloned();
        let error = self.sense_error.clone();
        let has_bridges = sense.as_ref().is_some_and(|item| !item.bridges.is_empty());
        let has_tensions = sense.as_ref().is_some_and(|item| !item.tensions.is_empty());
        if error.is_none() && !has_bridges && !has_tensions {
            return None;
        }

        let bridge_cols = if content_w >= 920.0 { 2 } else { 1 };
        let tension_cols = if content_w >= 1240.0 { 2 } else { 1 };

        let t = self.theme.clone();
        let mut column = div().flex().flex_col().gap_4().w_full();
        if let Some(message) = error {
            column = column.child(
                div()
                    .px_4()
                    .py_2()
                    .rounded(t.small_radius())
                    .bg(t.red.opacity(0.12))
                    .border_1()
                    .border_color(t.red.opacity(0.35))
                    .text_xs()
                    .text_color(t.red)
                    .child(message),
            );
        }
        if let Some(sense) = sense.as_ref().filter(|item| !item.bridges.is_empty()) {
            column = column.child(self.render_hidden_connections(window, sense, bridge_cols, cx));
        }
        if let Some(sense) = sense.as_ref().filter(|item| !item.tensions.is_empty()) {
            column = column.child(self.render_tension_band(sense, tension_cols, cx));
        }
        Some(column.into_any_element())
    }

    fn render_hidden_connections(
        &self,
        window: BriefWindow,
        sense: &CrossFeedSense,
        columns: usize,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = self.theme.clone();
        let mut card_items: Vec<AnyElement> = Vec::with_capacity(sense.bridges.len());
        for (index, bridge) in sense.bridges.iter().enumerate() {
            let color = relationship_color(bridge.relationship, &t);
            let mut chips = div().flex().flex_wrap().gap_2().w_full();
            for article in &bridge.articles {
                let art_id = article.article_id;
                let t_chip = t.clone();
                chips = chips.child(
                    div()
                        .id(gpui::SharedString::from(format!(
                            "bridge-chip-{index}-{art_id}"
                        )))
                        .cursor_pointer()
                        .flex()
                        .flex_col()
                        .gap_0p5()
                        .min_w(px(180.0))
                        .flex_1()
                        .px_2p5()
                        .py_1p5()
                        .rounded(t_chip.small_radius())
                        .bg(t_chip.bg_elevated)
                        .border_1()
                        .border_color(t_chip.border_subtle)
                        .hover(|style| style.border_color(t_chip.accent))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.open_article_in_reader(art_id, cx);
                        }))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1()
                                .text_xs()
                                .text_color(t_chip.fg_subtle)
                                .truncate()
                                .when(!article.category.trim().is_empty(), |row| {
                                    row.child(category_mark(&article.category, &t_chip))
                                        .child(
                                            div()
                                                .text_color(category_color(&article.category, &t_chip))
                                                .child(article.category.clone()),
                                        )
                                        .child("·")
                                })
                                .child(article.source_name.clone()),
                        )
                        .child(
                            div()
                                .text_xs()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(t_chip.fg_bright)
                                .child(article.headline.clone()),
                        ),
                );
            }

            card_items.push(
                div()
                    .flex()
                    .flex_col()
                    .gap_2p5()
                    .w_full()
                    .h_full()
                    .p_3p5()
                    .rounded(t.small_radius())
                    .bg(t.bg)
                    .border_1()
                    .border_color(t.border_subtle)
                    .child(
                        div().flex().items_center().child(
                            div()
                                .text_xs()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .px_2()
                                .py_0p5()
                                .rounded(t.small_radius())
                                .bg(color.opacity(0.16))
                                .text_color(color)
                                .child(bridge.relationship.label()),
                        ),
                    )
                    .child(
                        div()
                            .text_sm()
                            .line_height(px(21.0))
                            .text_color(t.fg)
                            .child(bridge.insight.clone()),
                    )
                    .child(chips)
                    .into_any_element(),
            );
        }
        let cards = balanced_grid(card_items, columns, 12.0);

        div()
            .flex()
            .flex_col()
            .gap_3()
            .w_full()
            .p_5()
            .rounded(t.radius())
            .bg(t.bg_dark)
            .border_1()
            .border_color(t.border_subtle)
            .child(band_heading(
                &t,
                "HIDDEN CONNECTIONS",
                &format!("Across your feeds · {}", window.label()),
                t.cyan,
            ))
            .child(cards)
    }

    fn render_tension_band(
        &self,
        sense: &CrossFeedSense,
        columns: usize,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = self.theme.clone();
        let mut card_items: Vec<AnyElement> = Vec::with_capacity(sense.tensions.len());
        for (index, tension) in sense.tensions.iter().enumerate() {
            let thesis_id = tension.thesis_article_id;
            let counter_id = tension.counter_article_id;
            card_items.push(
                div()
                    .flex()
                    .flex_col()
                    .gap_2p5()
                    .w_full()
                    .h_full()
                    .p_3p5()
                    .rounded(t.small_radius())
                    .bg(t.bg)
                    .border_1()
                    .border_color(t.border_subtle)
                    .child(
                        div()
                            .text_xs()
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(t.fg_bright)
                            .child(tension.topic.clone()),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .gap_3()
                            .w_full()
                            .child(self.tension_column(
                                format!("tension-thesis-{index}-{thesis_id}"),
                                thesis_id,
                                &tension.thesis_source,
                                &tension.thesis_headline,
                                &tension.thesis,
                                "Thesis",
                                t.green,
                                cx,
                            ))
                            .child(self.tension_column(
                                format!("tension-counter-{index}-{counter_id}"),
                                counter_id,
                                &tension.counter_source,
                                &tension.counter_headline,
                                &tension.counter_argument,
                                "Counter",
                                t.red,
                                cx,
                            )),
                    )
                    .into_any_element(),
            );
        }
        let cards = balanced_grid(card_items, columns, 12.0);

        div()
            .flex()
            .flex_col()
            .gap_3()
            .w_full()
            .p_5()
            .rounded(t.radius())
            .bg(t.bg_dark)
            .border_1()
            .border_color(t.border_subtle)
            .child(band_heading(
                &t,
                "TWO ANGLES",
                "Tension across feeds",
                t.orange,
            ))
            .child(cards)
    }

    #[allow(clippy::too_many_arguments)]
    fn tension_column(
        &self,
        id: String,
        article_id: i64,
        source: &str,
        headline: &str,
        claim: &str,
        eyebrow: &str,
        color: Hsla,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = self.theme.clone();
        let source = source.to_string();
        let headline = headline.to_string();
        let claim = claim.to_string();
        let eyebrow = eyebrow.to_string();
        div()
            .id(gpui::SharedString::from(id))
            .cursor_pointer()
            .flex_1()
            .min_w(px(220.0))
            .flex()
            .flex_col()
            .gap_1()
            .pl_3()
            .py_1()
            .border_l_2()
            .border_color(color)
            .rounded_r(t.small_radius())
            .hover(|style| style.bg(t.surface_hover))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.open_article_in_reader(article_id, cx);
            }))
            .child(
                div()
                    .text_xs()
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_color(color)
                    .child(eyebrow),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(t.fg_subtle)
                    .truncate()
                    .child(source),
            )
            .child(
                div()
                    .text_xs()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(t.fg_bright)
                    .child(headline),
            )
            .child(
                div()
                    .text_xs()
                    .line_height(px(18.0))
                    .text_color(t.fg)
                    .child(claim),
            )
    }
}

fn relationship_color(relationship: BridgeRelationship, theme: &OmarchyTheme) -> Hsla {
    match relationship {
        BridgeRelationship::TechnicalContext => theme.cyan,
        BridgeRelationship::PolicyImpact => theme.orange,
        BridgeRelationship::SecondOrderEffect => theme.magenta,
    }
}

fn band_heading(theme: &OmarchyTheme, title: &str, subtitle: &str, color: Hsla) -> gpui::Div {
    let title = title.to_string();
    let subtitle = subtitle.to_string();
    div()
        .flex()
        .items_center()
        .gap_2()
        .child(
            div()
                .text_xs()
                .font_weight(gpui::FontWeight::BOLD)
                .text_color(color)
                .child(title),
        )
        .child(div().flex_1().h(px(1.0)).bg(theme.border_subtle))
        .child(div().text_xs().text_color(theme.fg_subtle).child(subtitle))
}
