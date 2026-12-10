use chrono::{DateTime, Utc};
use gpui::{Context, div, prelude::*, px};

use crate::models::{FeedHealthStatus, truncate_clean};
use crate::ui::app::OmafeedApp;

fn format_relative_ts(ts: Option<DateTime<Utc>>) -> String {
    let Some(dt) = ts else {
        return "Never".into();
    };
    let diff = Utc::now().signed_duration_since(dt);
    if diff.num_seconds() < 60 {
        "just now".into()
    } else if diff.num_minutes() < 60 {
        format!("{}m ago", diff.num_minutes())
    } else if diff.num_hours() < 24 {
        format!("{}h ago", diff.num_hours())
    } else if diff.num_days() < 30 {
        format!("{}d ago", diff.num_days())
    } else {
        dt.format("%b %d, %Y").to_string()
    }
}

impl OmafeedApp {
    pub fn render_settings_health_tab(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme.clone();

        let total_count = self.feed_health.len();
        let failing_count = self
            .feed_health
            .iter()
            .filter(|r| r.status == FeedHealthStatus::Failing)
            .count();
        let noisy_count = self
            .feed_health
            .iter()
            .filter(|r| r.status == FeedHealthStatus::Noisy)
            .count();
        let dormant_count = self
            .feed_health
            .iter()
            .filter(|r| r.status == FeedHealthStatus::Dormant)
            .count();
        let healthy_count = self
            .feed_health
            .iter()
            .filter(|r| r.status == FeedHealthStatus::Healthy)
            .count();

        let filter_pill = |id: &'static str,
                           target: Option<FeedHealthStatus>,
                           label: String,
                           badge_color: Option<gpui::Hsla>,
                           cx: &mut Context<Self>| {
            let active = self.health_filter == target;
            let t_p = self.theme.clone();
            div()
                .id(id)
                .cursor_pointer()
                .px_2p5()
                .py_1()
                .rounded(t_p.small_radius())
                .border_1()
                .border_color(if active {
                    badge_color.unwrap_or(t_p.accent)
                } else {
                    t_p.border_subtle
                })
                .bg(if active {
                    badge_color
                        .map(|c| c.opacity(0.2))
                        .unwrap_or(t_p.accent_soft)
                } else {
                    t_p.bg_dark
                })
                .text_xs()
                .font_weight(if active {
                    gpui::FontWeight::SEMIBOLD
                } else {
                    gpui::FontWeight::MEDIUM
                })
                .text_color(if active {
                    badge_color.unwrap_or(t_p.accent)
                } else {
                    t_p.fg_muted
                })
                .hover(|s| s.bg(t_p.surface_hover).text_color(t_p.fg_bright))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.health_filter = target;
                    cx.notify();
                }))
                .child(label)
        };

        let summary_bar = div()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_1p5()
                    .child(filter_pill(
                        "health-filter-all",
                        None,
                        format!("All ({total_count})"),
                        None,
                        cx,
                    ))
                    .child(filter_pill(
                        "health-filter-failing",
                        Some(FeedHealthStatus::Failing),
                        format!("Failing ({failing_count})"),
                        Some(t.red),
                        cx,
                    ))
                    .child(filter_pill(
                        "health-filter-noisy",
                        Some(FeedHealthStatus::Noisy),
                        format!("Noisy ({noisy_count})"),
                        Some(t.orange),
                        cx,
                    ))
                    .child(filter_pill(
                        "health-filter-dormant",
                        Some(FeedHealthStatus::Dormant),
                        format!("Dormant ({dormant_count})"),
                        Some(t.blue),
                        cx,
                    ))
                    .child(filter_pill(
                        "health-filter-healthy",
                        Some(FeedHealthStatus::Healthy),
                        format!("Healthy ({healthy_count})"),
                        Some(t.green),
                        cx,
                    )),
            )
            .child(
                div()
                    .id("health-refresh-all")
                    .cursor_pointer()
                    .px_2p5()
                    .py_1()
                    .rounded(t.small_radius())
                    .bg(t.bg_elevated)
                    .border_1()
                    .border_color(t.border_subtle)
                    .text_xs()
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(if self.refreshing { t.accent } else { t.fg_bright })
                    .hover(|s| s.bg(t.surface_hover))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.refresh_all_feeds(cx);
                    }))
                    .child(if self.refreshing {
                        "Refreshing…"
                    } else {
                        "↻ Refresh All"
                    }),
            );

        let table_header = div()
            .flex()
            .items_center()
            .gap_2()
            .px_3()
            .py_1p5()
            .rounded(t.small_radius())
            .bg(t.bg_darker)
            .border_1()
            .border_color(t.border_subtle)
            .text_xs()
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .text_color(t.fg_muted)
            .child(div().flex_1().min_w(px(0.0)).child("Feed"))
            .child(div().w(px(76.0)).flex_shrink_0().child("Status"))
            .child(div().w(px(72.0)).flex_shrink_0().child("Volume"))
            .child(div().w(px(116.0)).flex_shrink_0().child("Read / Backlog"))
            .child(div().w(px(164.0)).flex_shrink_0().child("Actions"));

        let filtered: Vec<_> = self
            .feed_health
            .iter()
            .filter(|r| self.health_filter.is_none_or(|f| r.status == f))
            .cloned()
            .collect();

        let mut rows = div().flex().flex_col().gap_1p5();
        if filtered.is_empty() {
            rows = rows.child(
                div()
                    .p_6()
                    .rounded(t.small_radius())
                    .bg(t.bg_dark)
                    .border_1()
                    .border_color(t.border_subtle)
                    .text_xs()
                    .text_color(t.fg_muted)
                    .child(if self.feed_health.is_empty() {
                        "No subscribed feeds yet. Add a feed or explore Discover to see health metrics."
                    } else {
                        "No feeds match this health filter."
                    }),
            );
        } else {
            for report in filtered {
                let feed_id = report.feed_id;
                let is_repairing = self.repairing_feed_ids.contains(&feed_id);
                let t_r = t.clone();

                let (badge_bg, badge_border, badge_fg) = match report.status {
                    FeedHealthStatus::Failing => {
                        (t_r.red.opacity(0.16), t_r.red.opacity(0.45), t_r.red)
                    }
                    FeedHealthStatus::Noisy => (
                        t_r.orange.opacity(0.16),
                        t_r.orange.opacity(0.45),
                        t_r.orange,
                    ),
                    FeedHealthStatus::Dormant => {
                        (t_r.blue.opacity(0.14), t_r.blue.opacity(0.35), t_r.blue)
                    }
                    FeedHealthStatus::Healthy => (
                        t_r.green.opacity(0.15),
                        t_r.green.opacity(0.4),
                        t_r.green,
                    ),
                };

                let subtitle = if let Some(err) = &report.last_error {
                    let fails = if report.consecutive_failures > 1 {
                        format!(" ({}×)", report.consecutive_failures)
                    } else {
                        String::new()
                    };
                    format!("Error{fails}: {}", truncate_clean(err, 68))
                } else {
                    format!(
                        "{} · Checked {} · Last post {}",
                        report.category,
                        format_relative_ts(report.last_fetched_at),
                        format_relative_ts(report.last_published_at),
                    )
                };

                let volume_label = if report.posts_per_week < 0.05 {
                    "0/wk".to_string()
                } else {
                    format!("{:.1}/wk", report.posts_per_week)
                };

                let read_label = if report.total_articles == 0 {
                    "— · 0 unread".to_string()
                } else {
                    format!(
                        "{:.0}% · {} unread",
                        report.read_ratio * 100.0,
                        report.unread_articles
                    )
                };

                let is_failing = report.status == FeedHealthStatus::Failing;

                rows = rows.child(
                    div()
                        .id(("health-row", feed_id as usize))
                        .flex()
                        .items_center()
                        .gap_2()
                        .px_3()
                        .py_2()
                        .rounded(t_r.small_radius())
                        .bg(t_r.bg_dark)
                        .border_1()
                        .border_color(if is_failing {
                            t_r.red.opacity(0.35)
                        } else {
                            t_r.border_subtle
                        })
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.0))
                                .flex()
                                .flex_col()
                                .gap_0p5()
                                .child(
                                    div()
                                        .text_xs()
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(t_r.fg_bright)
                                        .truncate()
                                        .child(report.title.clone()),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(if report.last_error.is_some() {
                                            t_r.red
                                        } else {
                                            t_r.fg_muted
                                        })
                                        .truncate()
                                        .child(subtitle),
                                ),
                        )
                        .child(
                            div().w(px(76.0)).flex_shrink_0().child(
                                div()
                                    .inline_flex()
                                    .items_center()
                                    .px_2()
                                    .py_0p5()
                                    .rounded(t_r.small_radius())
                                    .bg(badge_bg)
                                    .border_1()
                                    .border_color(badge_border)
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(badge_fg)
                                    .child(report.status.label()),
                            ),
                        )
                        .child(
                            div()
                                .w(px(72.0))
                                .flex_shrink_0()
                                .text_xs()
                                .font_family(t_r.mono_font.clone())
                                .text_color(if report.status == FeedHealthStatus::Noisy {
                                    t_r.orange
                                } else {
                                    t_r.fg
                                })
                                .child(volume_label),
                        )
                        .child(
                            div()
                                .w(px(116.0))
                                .flex_shrink_0()
                                .text_xs()
                                .text_color(if report.unread_articles >= 30 {
                                    t_r.orange
                                } else {
                                    t_r.fg_muted
                                })
                                .truncate()
                                .child(read_label),
                        )
                        .child(
                            div()
                                .w(px(164.0))
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .gap_1p5()
                                .child(
                                    div()
                                        .id(("health-repair", feed_id as usize))
                                        .cursor_pointer()
                                        .px_2()
                                        .py_1()
                                        .rounded(t_r.small_radius())
                                        .bg(if is_failing {
                                            t_r.accent
                                        } else {
                                            t_r.bg_elevated
                                        })
                                        .border_1()
                                        .border_color(if is_failing {
                                            t_r.accent
                                        } else {
                                            t_r.border_subtle
                                        })
                                        .text_xs()
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .text_color(if is_failing {
                                            t_r.accent_fg
                                        } else {
                                            t_r.fg
                                        })
                                        .opacity(if is_repairing { 0.6 } else { 1.0 })
                                        .hover(|s| s.opacity(0.88))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.auto_repair_feed(feed_id, cx);
                                        }))
                                        .child(if is_repairing {
                                            "Repairing…"
                                        } else {
                                            "Auto-Repair"
                                        }),
                                )
                                .child(
                                    div()
                                        .id(("health-unsub", feed_id as usize))
                                        .cursor_pointer()
                                        .px_2()
                                        .py_1()
                                        .rounded(t_r.small_radius())
                                        .bg(t_r.bg_elevated)
                                        .border_1()
                                        .border_color(t_r.border_subtle)
                                        .text_xs()
                                        .text_color(t_r.fg_muted)
                                        .hover(|s| {
                                            s.bg(t_r.red.opacity(0.16))
                                                .border_color(t_r.red.opacity(0.5))
                                                .text_color(t_r.red)
                                        })
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.delete_feed(feed_id, cx);
                                        }))
                                        .child("Unsub"),
                                ),
                        ),
                );
            }
        }

        div()
            .flex()
            .flex_col()
            .gap_2p5()
            .child(summary_bar)
            .child(table_header)
            .child(
                div()
                    .id("feed-health-scroll")
                    .overflow_y_scroll()
                    .track_scroll(&self.health_scroll)
                    .max_h(px(360.0))
                    .child(rows),
            )
    }
}
