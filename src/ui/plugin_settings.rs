use gpui::prelude::*;
use gpui::{Context, div};

use crate::top_stories::{
    install_bar_plugin, query_bar_plugin_status, uninstall_bar_plugin,
};
use crate::ui::app::OmafeedsApp;

impl OmafeedsApp {
    pub fn refresh_bar_plugin_status(&mut self, cx: &mut Context<Self>) {
        if self.bar_plugin_busy {
            return;
        }
        cx.spawn(async move |this, cx| {
            let status = cx
                .background_executor()
                .spawn(async move { query_bar_plugin_status() })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.bar_plugin_status = status;
                cx.notify();
            });
        })
        .detach();
    }

    pub fn run_install_bar_plugin(&mut self, add_to_bar: bool, cx: &mut Context<Self>) {
        if self.bar_plugin_busy {
            return;
        }
        self.bar_plugin_busy = true;
        self.error_message = None;
        self.status_message = Some("Installing Omarchy top-bar plugin…".into());
        cx.notify();

        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { install_bar_plugin(add_to_bar) })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.bar_plugin_busy = false;
                match result {
                    Ok(status) => {
                        app.bar_plugin_status = status;
                        app.sync_bar_status();
                        app.status_message = Some(if add_to_bar {
                            "Omarchy top-bar plugin installed and added to the bar.".into()
                        } else {
                            "Omarchy top-bar plugin updated.".into()
                        });
                    }
                    Err(err) => {
                        app.error_message = Some(format!("Plugin install failed: {err}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn run_uninstall_bar_plugin(&mut self, cx: &mut Context<Self>) {
        if self.bar_plugin_busy {
            return;
        }
        self.bar_plugin_busy = true;
        self.error_message = None;
        self.status_message = Some("Removing Omarchy top-bar plugin…".into());
        cx.notify();

        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { uninstall_bar_plugin() })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.bar_plugin_busy = false;
                match result {
                    Ok(status) => {
                        app.bar_plugin_status = status;
                        app.status_message =
                            Some("Omarchy top-bar plugin uninstalled.".into());
                    }
                    Err(err) => {
                        app.error_message = Some(format!("Plugin uninstall failed: {err}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn render_settings_plugin_tab(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme.clone();
        let status = &self.bar_plugin_status;
        let busy = self.bar_plugin_busy;

        let (badge_label, badge_color) = if status.installed && status.active_on_bar && status.up_to_date {
            ("Active on Bar", t.green)
        } else if status.installed && !status.up_to_date {
            ("Update Available", t.yellow)
        } else if status.installed {
            ("Installed (Not on Bar)", t.accent)
        } else {
            ("Not Installed", t.fg_muted)
        };

        let status_detail = if status.installed {
            let suffix = if status.legacy_present {
                " · Legacy mtd3v.omafeed copy will be cleaned up on update"
            } else if !status.up_to_date {
                " · Newer plugin files bundled with Omafeeds"
            } else {
                " · Up to date"
            };
            format!("{}{}", status.install_dir.display(), suffix)
        } else {
            format!("Will install to {}", status.install_dir.display())
        };

        let primary_label = if busy {
            "Working…"
        } else if !status.installed {
            "Install & Add to Bar"
        } else if !status.up_to_date {
            "Update Plugin"
        } else if !status.active_on_bar {
            "Add to Top Bar"
        } else {
            "Reinstall Plugin"
        };

        let add_to_bar = !status.installed || !status.active_on_bar;

        let mut story_count_row = div().flex().gap_1p5();
        for count in [3usize, 5, 8, 10] {
            let active = self.settings.bar_plugin_story_count == count;
            let t_c = t.clone();
            story_count_row = story_count_row.child(
                div()
                    .id(gpui::SharedString::from(format!("bar-stories-{count}")))
                    .cursor_pointer()
                    .px_2p5()
                    .py_1()
                    .rounded(t_c.small_radius())
                    .bg(if active { t_c.accent } else { t_c.bg_elevated })
                    .text_xs()
                    .text_color(if active { t_c.accent_fg } else { t_c.fg })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.settings.bar_plugin_story_count = count;
                        let _ = this.settings.save();
                        this.sync_bar_status();
                        cx.notify();
                    }))
                    .child(format!("{count}")),
            );
        }

        let mut refresh_row = div().flex().gap_1p5();
        for (mins, label) in [(0u32, "Manual"), (5, "5m"), (15, "15m"), (30, "30m"), (60, "60m")] {
            let active = self.settings.refresh_interval_minutes == mins;
            let t_r = t.clone();
            refresh_row = refresh_row.child(
                div()
                    .id(gpui::SharedString::from(format!("bar-refresh-{label}")))
                    .cursor_pointer()
                    .px_2p5()
                    .py_1()
                    .rounded(t_r.small_radius())
                    .bg(if active { t_r.accent } else { t_r.bg_elevated })
                    .text_xs()
                    .text_color(if active { t_r.accent_fg } else { t_r.fg })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.settings.refresh_interval_minutes = mins;
                        let _ = this.settings.save();
                        cx.notify();
                    }))
                    .child(label),
            );
        }

        let toggle_row = |id: &'static str,
                          title: &'static str,
                          subtitle: &'static str,
                          enabled: bool,
                          on_toggle: Box<dyn Fn(&mut OmafeedsApp) + 'static>,
                          cx: &mut Context<Self>| {
            let t_row = t.clone();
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
                                .text_xs()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(t_row.fg_bright)
                                .child(title),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(t_row.fg_subtle)
                                .child(subtitle),
                        ),
                )
                .child(
                    div()
                        .id(id)
                        .cursor_pointer()
                        .px_2p5()
                        .py_1()
                        .rounded(t_row.small_radius())
                        .bg(if enabled { t_row.accent } else { t_row.bg_elevated })
                        .text_xs()
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(if enabled { t_row.accent_fg } else { t_row.fg_muted })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            on_toggle(this);
                            let _ = this.settings.save();
                            this.sync_bar_status();
                            cx.notify();
                        }))
                        .child(if enabled { "On" } else { "Off" }),
                )
        };

        let mut action_row = div().flex().items_center().gap_2().pt_1();
        action_row = action_row.child(
            div()
                .id("bar-plugin-install")
                .cursor_pointer()
                .px_3()
                .py_1p5()
                .rounded(t.small_radius())
                .bg(t.accent)
                .text_xs()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(t.accent_fg)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.run_install_bar_plugin(add_to_bar, cx);
                }))
                .child(primary_label),
        );

        if status.installed {
            action_row = action_row.child(
                div()
                    .id("bar-plugin-uninstall")
                    .cursor_pointer()
                    .px_3()
                    .py_1p5()
                    .rounded(t.small_radius())
                    .bg(t.bg_elevated)
                    .border_1()
                    .border_color(t.border)
                    .text_xs()
                    .text_color(t.red)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.run_uninstall_bar_plugin(cx);
                    }))
                    .child("Uninstall"),
            );
        }

        action_row = action_row.child(
            div()
                .id("bar-plugin-sync-now")
                .cursor_pointer()
                .px_3()
                .py_1p5()
                .rounded(t.small_radius())
                .bg(t.bg_elevated)
                .text_xs()
                .text_color(t.fg)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.sync_bar_status();
                    this.refresh_bar_plugin_status(cx);
                    this.status_message = Some("Top-bar briefing snapshot refreshed.".into());
                    cx.notify();
                }))
                .child("Sync Bar Now"),
        );

        div()
            .flex()
            .flex_col()
            .gap_3p5()
            .child(
                div()
                    .p_3p5()
                    .rounded(t.small_radius())
                    .bg(t.bg_dark)
                    .border_1()
                    .border_color(t.border_subtle)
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
                                    .text_sm()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.fg_bright)
                                    .child("Omarchy Top-Bar Plugin (mtd3v.omafeeds)"),
                            )
                            .child(
                                div()
                                    .px_2()
                                    .py_0p5()
                                    .rounded(t.small_radius())
                                    .bg(t.bg_elevated)
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(badge_color)
                                    .child(badge_label),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(t.fg_muted)
                            .child(status_detail),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(t.fg_subtle)
                            .child("Click the bar icon to toggle the briefing panel, Esc or click outside to close, or right-click to jump straight to the Daily Brief."),
                    )
                    .child(action_row),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.fg_bright)
                                    .child("Stories in Popup"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(t.fg_subtle)
                                    .child("Number of top briefing cards shown in the bar panel"),
                            ),
                    )
                    .child(story_count_row),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.fg_bright)
                                    .child("Auto-Refresh Interval"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(t.fg_subtle)
                                    .child("Shared feed sync cadence that updates the bar status"),
                            ),
                    )
                    .child(refresh_row),
            )
            .child(toggle_row(
                "bar-toggle-unread",
                "Show Unread Count Badge",
                "Display unread count next to the Omafeeds icon in the horizontal bar",
                self.settings.bar_plugin_show_unread_badge,
                Box::new(|app| {
                    app.settings.bar_plugin_show_unread_badge =
                        !app.settings.bar_plugin_show_unread_badge;
                }),
                cx,
            ))
            .child(toggle_row(
                "bar-toggle-breaking",
                "Highlight Breaking News",
                "Use urgent accent color in the bar and cards when breaking stories arrive",
                self.settings.bar_plugin_highlight_breaking,
                Box::new(|app| {
                    app.settings.bar_plugin_highlight_breaking =
                        !app.settings.bar_plugin_highlight_breaking;
                }),
                cx,
            ))
            .child(toggle_row(
                "bar-toggle-summaries",
                "Show Story Summaries",
                "Include compact 2-line summaries beneath headlines in the popup",
                self.settings.bar_plugin_show_summaries,
                Box::new(|app| {
                    app.settings.bar_plugin_show_summaries =
                        !app.settings.bar_plugin_show_summaries;
                }),
                cx,
            ))
    }
}
