use gpui::{Context, MouseButton, Window, div, prelude::*, px};

use crate::models::{BriefCoverage, CoverageComparison};
use crate::ui::app::OmafeedsApp;

impl OmafeedsApp {
    pub fn render_compare_coverage_modal(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = self.theme.clone();
        let story = self.active_coverage_story.clone();
        let active_key = self.active_coverage_key.clone();
        let comparison = active_key
            .as_ref()
            .and_then(|k| self.coverage_cache.get(k))
            .cloned();
        let is_busy = active_key.is_some() && self.coverage_busy_key == active_key;
        let error = self.coverage_error.clone();
        let active_agent = self.active_agent_label();

        let headline = comparison
            .as_ref()
            .map(|c| c.story_headline.clone())
            .or_else(|| story.as_ref().map(|s| s.headline.clone()))
            .unwrap_or_else(|| "Compare Coverage".into());

        let sources: Vec<BriefCoverage> = if let Some(cmp) = &comparison
            && !cmp.sources.is_empty()
        {
            cmp.sources.clone()
        } else if let Some(s) = &story {
            let mut list = Vec::with_capacity(1 + s.also_covered_by.len());
            list.push(BriefCoverage {
                article_id: s.article_id,
                source_name: s.source_name.clone(),
                title: s.headline.clone(),
                url: s.url.clone(),
            });
            list.extend(s.also_covered_by.iter().cloned());
            list
        } else {
            Vec::new()
        };

        let source_count = sources.len();

        // Clickable source strip
        let mut sources_row = div().flex().flex_wrap().items_center().gap_1p5();
        for (idx, src) in sources.iter().enumerate() {
            let art_id = src.article_id;
            let url = src.url.clone();
            let mid_url = src.url.clone();
            let is_lead = idx == 0;
            let t_s = t.clone();
            sources_row = sources_row.child(
                div()
                    .id(("cmp-src", art_id as usize))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .px_2p5()
                    .py_1()
                    .rounded(t_s.small_radius())
                    .bg(if is_lead {
                        t_s.accent_soft
                    } else {
                        t_s.bg_elevated
                    })
                    .border_1()
                    .border_color(if is_lead {
                        t_s.accent.opacity(0.45)
                    } else {
                        t_s.border_subtle
                    })
                    .hover(|s| s.border_color(t_s.accent))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.active_modal = None;
                        this.open_article_in_reader(art_id, cx);
                    }))
                    .on_mouse_down(
                        MouseButton::Middle,
                        cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.open_article_in_browser(&mid_url, cx);
                        }),
                    )
                    .child(
                        div()
                            .text_xs()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(if is_lead { t_s.accent } else { t_s.fg_bright })
                            .child(src.source_name.clone()),
                    )
                    .when(is_lead, |el| {
                        el.child(
                            div()
                                .text_xs()
                                .text_color(t_s.fg_subtle)
                                .child("· Lead"),
                        )
                    })
                    .when(!url.is_empty(), |el| {
                        let u = url.clone();
                        el.child(
                            div()
                                .id(("cmp-src-ext", art_id as usize))
                                .cursor_pointer()
                                .px_1()
                                .rounded(t_s.small_radius())
                                .text_xs()
                                .text_color(t_s.fg_muted)
                                .hover(|s| s.text_color(t_s.fg_bright).bg(t_s.surface_hover))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.open_article_in_browser(&u, cx);
                                }))
                                .child("↗"),
                        )
                    }),
            );
        }

        // Scrollable body content
        let mut body_col = div().flex().flex_col().gap_4();

        if is_busy && comparison.is_some() {
            body_col = body_col.child(
                div()
                    .px_3p5()
                    .py_2()
                    .rounded(t.small_radius())
                    .bg(t.magenta.opacity(0.14))
                    .border_1()
                    .border_color(t.magenta.opacity(0.4))
                    .text_xs()
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(t.magenta)
                    .child(format!(
                        "✦ Re-comparing {source_count} sources with {active_agent}…"
                    )),
            );
        }

        if let Some(err_msg) = error {
            let retry_story = story.clone();
            body_col = body_col.child(
                div()
                    .p_3p5()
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
                            .line_height(px(18.0))
                            .text_color(t.red)
                            .child(err_msg),
                    )
                    .when_some(retry_story, |el, st| {
                        el.child(
                            div()
                                .id("cmp-retry-btn")
                                .cursor_pointer()
                                .px_2p5()
                                .py_1()
                                .rounded(t.small_radius())
                                .bg(t.bg_elevated)
                                .border_1()
                                .border_color(t.border_subtle)
                                .text_xs()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(t.fg_bright)
                                .hover(|s| s.border_color(t.accent))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.compare_story_coverage(st.clone(), true, cx);
                                }))
                                .child("↻ Retry"),
                        )
                    }),
            );
        }

        if let Some(cmp) = &comparison {
            body_col = body_col.child(self.render_comparison_sections(cmp, cx));
        } else if is_busy {
            let names: Vec<String> = sources.iter().map(|s| s.source_name.clone()).collect();
            body_col = body_col.child(
                div()
                    .py_8()
                    .px_6()
                    .rounded(t.radius())
                    .bg(t.bg_dark)
                    .border_1()
                    .border_color(t.border_subtle)
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_2p5()
                    .child(div().text_xl().text_color(t.magenta).child("✦"))
                    .child(
                        div()
                            .text_sm()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.fg_bright)
                            .child(format!(
                                "Comparing coverage across {source_count} sources with {active_agent}…"
                            )),
                    )
                    .when(!names.is_empty(), |el| {
                        el.child(
                            div()
                                .text_xs()
                                .text_color(t.fg_muted)
                                .child(names.join(" · ")),
                        )
                    }),
            );
        }

        let agent_badge = comparison
            .as_ref()
            .filter(|c| !c.agent_name.is_empty())
            .map(|c| {
                let ts = c
                    .generated_at
                    .with_timezone(&chrono::Local)
                    .format("%b %d · %H:%M");
                format!("✦ {} · {}", c.agent_name, ts)
            });

        let recompare_story = story.clone();

        div()
            .id("compare-coverage-dialog")
            .on_click(|_, _, cx| cx.stop_propagation())
            .w(px(880.0))
            .max_w(px(940.0))
            .max_h(px(760.0))
            .p_6()
            .rounded(t.radius())
            .bg(t.bg)
            .border_1()
            .border_color(t.border)
            .shadow_lg()
            .flex()
            .flex_col()
            .gap_4()
            // Modal header
            .child(
                div()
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
                            .gap_1()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .flex_wrap()
                                    .gap_2()
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_weight(gpui::FontWeight::BOLD)
                                            .text_color(t.magenta)
                                            .child(format!(
                                                "✦ COVERAGE COMPARISON · {source_count} SOURCES"
                                            )),
                                    )
                                    .when_some(agent_badge, |el, badge| {
                                        el.child(
                                            div()
                                                .text_xs()
                                                .px_2()
                                                .py_0p5()
                                                .rounded(t.small_radius())
                                                .bg(t.bg_elevated)
                                                .text_color(t.fg_muted)
                                                .child(badge),
                                        )
                                    }),
                            )
                            .child(
                                div()
                                    .text_xl()
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .line_height(px(28.0))
                                    .text_color(t.fg_bright)
                                    .child(headline),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .flex_shrink_0()
                            .when_some(recompare_story, |el, st| {
                                el.child(
                                    div()
                                        .id("cmp-recompare-btn")
                                        .cursor_pointer()
                                        .px_2p5()
                                        .py_1()
                                        .rounded(t.small_radius())
                                        .bg(t.bg_elevated)
                                        .border_1()
                                        .border_color(t.border_subtle)
                                        .text_xs()
                                        .text_color(t.fg_muted)
                                        .hover(|s| {
                                            s.border_color(t.accent).text_color(t.fg_bright)
                                        })
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.compare_story_coverage(st.clone(), true, cx);
                                        }))
                                        .child(if is_busy {
                                            "Comparing…"
                                        } else {
                                            "↻ Re-compare"
                                        }),
                                )
                            })
                            .child(
                                div()
                                    .id("close-compare-coverage")
                                    .cursor_pointer()
                                    .px_2()
                                    .py_1()
                                    .rounded(t.small_radius())
                                    .bg(t.bg_elevated)
                                    .text_xs()
                                    .text_color(t.fg_muted)
                                    .hover(|s| s.bg(t.surface_hover).text_color(t.fg_bright))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.active_modal = None;
                                        this.focus_handle.focus(window, cx);
                                        cx.notify();
                                    }))
                                    .child("✕"),
                            ),
                    ),
            )
            // Sources strip
            .when(!sources.is_empty(), |el| {
                el.child(
                    div()
                        .pb_3()
                        .border_b_1()
                        .border_color(t.border_subtle)
                        .child(sources_row),
                )
            })
            // Scrollable comparison body
            .child(
                div()
                    .id("compare-coverage-scroll")
                    .flex_1()
                    .min_h(px(0.0))
                    .overflow_y_scroll()
                    .track_scroll(&self.coverage_scroll)
                    .pr_1()
                    .child(body_col),
            )
    }

    fn render_comparison_sections(
        &self,
        cmp: &CoverageComparison,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = self.theme.clone();
        let mut col = div().flex().flex_col().gap_4();

        // 1. Consensus
        if !cmp.consensus.is_empty() {
            let mut items = div().flex().flex_col().gap_1p5();
            for point in &cmp.consensus {
                items = items.child(
                    div()
                        .flex()
                        .items_start()
                        .gap_2()
                        .text_sm()
                        .line_height(px(21.0))
                        .text_color(t.fg_bright)
                        .child(div().text_color(t.green).child("•"))
                        .child(div().flex_1().child(point.clone())),
                );
            }
            col = col.child(
                div()
                    .p_4()
                    .rounded(t.radius())
                    .bg(t.green.opacity(0.08))
                    .border_1()
                    .border_color(t.green.opacity(0.32))
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(t.green)
                            .child("✓ CONSENSUS · AGREED FACTS"),
                    )
                    .child(items),
            );
        }

        // 2. Unique Details per Source
        if !cmp.unique_details.is_empty() {
            let mut grid = div().flex().flex_wrap().gap_3().w_full();
            for (idx, item) in cmp.unique_details.iter().enumerate() {
                let t_u = t.clone();
                let mut bullets = div().flex().flex_col().gap_1();
                for detail in &item.details {
                    bullets = bullets.child(
                        div()
                            .flex()
                            .items_start()
                            .gap_1p5()
                            .text_xs()
                            .line_height(px(19.0))
                            .text_color(t_u.fg)
                            .child(div().text_color(t_u.accent).child("▪"))
                            .child(div().flex_1().child(detail.clone())),
                    );
                }

                let header = if let Some(art_id) = item.article_id {
                    div()
                        .id(("cmp-uniq-src", idx))
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .hover(|s| s.opacity(0.85))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.active_modal = None;
                            this.open_article_in_reader(art_id, cx);
                        }))
                        .child(
                            div()
                                .text_xs()
                                .font_weight(gpui::FontWeight::BOLD)
                                .text_color(t_u.accent)
                                .child(item.source_name.clone()),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(t_u.fg_subtle)
                                .child("Read →"),
                        )
                        .into_any_element()
                } else {
                    div()
                        .text_xs()
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(t_u.accent)
                        .child(item.source_name.clone())
                        .into_any_element()
                };

                grid = grid.child(
                    div()
                        .flex_1()
                        .min_w(px(340.0))
                        .p_3p5()
                        .rounded(t_u.radius())
                        .bg(t_u.bg_dark)
                        .border_1()
                        .border_color(t_u.border_subtle)
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(header)
                        .child(bullets),
                );
            }

            col = col.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2p5()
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
                                    .child("◆ UNIQUE DETAILS BY SOURCE"),
                            )
                            .child(div().flex_1().h(px(1.0)).bg(t.border_subtle)),
                    )
                    .child(grid),
            );
        }

        // 3. Framing & Angle Differences
        if !cmp.framing_differences.is_empty() {
            let mut diffs_col = div().flex().flex_col().gap_2p5();
            for diff in &cmp.framing_differences {
                let mut angles_col = div().flex().flex_col().gap_1p5();
                for sa in &diff.source_angles {
                    angles_col = angles_col.child(
                        div()
                            .flex()
                            .items_start()
                            .gap_2()
                            .child(
                                div()
                                    .px_2()
                                    .py_0p5()
                                    .rounded(t.small_radius())
                                    .bg(t.bg_elevated)
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.fg_bright)
                                    .flex_shrink_0()
                                    .child(sa.source_name.clone()),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .text_xs()
                                    .line_height(px(19.0))
                                    .text_color(t.fg_muted)
                                    .child(sa.angle.clone()),
                            ),
                    );
                }

                diffs_col = diffs_col.child(
                    div()
                        .p_3p5()
                        .rounded(t.radius())
                        .bg(t.magenta.opacity(0.07))
                        .border_1()
                        .border_color(t.magenta.opacity(0.28))
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(
                            div()
                                .text_xs()
                                .font_weight(gpui::FontWeight::BOLD)
                                .text_color(t.magenta)
                                .child(diff.aspect.clone()),
                        )
                        .when(!diff.comparison.is_empty(), |el| {
                            el.child(
                                div()
                                    .text_sm()
                                    .line_height(px(20.0))
                                    .text_color(t.fg_bright)
                                    .child(diff.comparison.clone()),
                            )
                        })
                        .when(!diff.source_angles.is_empty(), |el| el.child(angles_col)),
                );
            }

            col = col.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2p5()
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
                                    .child("⇄ FRAMING & ANGLE DIFFERENCES"),
                            )
                            .child(div().flex_1().h(px(1.0)).bg(t.border_subtle)),
                    )
                    .child(diffs_col),
            );
        }

        col
    }
}
