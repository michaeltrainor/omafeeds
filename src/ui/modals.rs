use gpui::{Context, Window, div, prelude::*, px};

use crate::catalog::all_catalog_categories;
use crate::config::{PipCorner, VideoPipMode};
use crate::models::PresentationMode;
use crate::ui::app::{ActiveModal, OmafeedsApp, SettingsTab};
use crate::ui::category_mark::{category_color, category_mark, category_soft};

impl OmafeedsApp {
    pub fn render_modal_backdrop(
        &self,
        modal: ActiveModal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let is_palette = modal == ActiveModal::CommandPalette;
        let dialog = match modal {
            ActiveModal::AddFeed => self.render_add_feed_modal(window, cx).into_any_element(),
            ActiveModal::Settings => self.render_settings_modal(window, cx).into_any_element(),
            ActiveModal::Shortcuts => self.render_shortcuts_modal(cx).into_any_element(),
            ActiveModal::CommandPalette => self
                .render_command_palette_modal(window, cx)
                .into_any_element(),
            ActiveModal::CompareCoverage => self
                .render_compare_coverage_modal(window, cx)
                .into_any_element(),
        };

        div()
            .id("modal-backdrop")
            .absolute()
            .inset_0()
            .bg(gpui::black().opacity(0.55))
            .flex()
            .when(is_palette, |el| el.items_start().pt(px(80.0)))
            .when(!is_palette, |el| el.items_center())
            .justify_center()
            .p_6()
            .on_click(cx.listener(|this, _, window, cx| {
                this.active_modal = None;
                this.focus_handle.focus(window, cx);
                cx.notify();
            }))
            .child(dialog)
    }

    fn render_add_feed_modal(&self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme.clone();

        let mut quick_cats = div().flex().flex_wrap().gap_1();
        for cat in all_catalog_categories().into_iter().take(8) {
            let t_c = t.clone();
            quick_cats = quick_cats.child(
                div()
                    .id(gpui::SharedString::from(format!("quick-cat-{cat}")))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .gap_1()
                    .px_2()
                    .py_0p5()
                    .rounded(t_c.small_radius())
                    .bg(category_soft(cat, &t_c))
                    .border_1()
                    .border_color(category_color(cat, &t_c).opacity(0.45))
                    .text_xs()
                    .text_color(category_color(cat, &t_c))
                    .hover(|s| s.opacity(0.85))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.add_feed_category_input
                            .update(cx, |i, cx| i.set_text(cat, cx));
                    }))
                    .child(category_mark(cat, &t_c))
                    .child(cat),
            );
        }

        div()
            .id("add-feed-dialog")
            .on_click(|_, _, cx| cx.stop_propagation())
            .w(px(520.0))
            .p_6()
            .rounded(t.radius())
            .bg(t.modal_bg())
            .border_1()
            .border_color(t.glass_border())
            .shadow_lg()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_base()
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(t.fg_bright)
                            .child("Subscribe to Feed"),
                    )
                    .child(
                        div()
                            .id("close-add-feed")
                            .cursor_pointer()
                            .px_1p5()
                            .py_0p5()
                            .rounded(t.small_radius())
                            .text_sm()
                            .text_color(t.fg_muted)
                            .hover(|s| s.bg(t.surface_hover).text_color(t.fg_bright))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.active_modal = None;
                                this.focus_handle.focus(window, cx);
                                cx.notify();
                            }))
                            .child("✕"),
                    ),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(t.fg_muted)
                    .child("Paste any RSS, Atom, JSON Feed, YouTube channel, or website URL — Omafeeds automatically discovers the feed."),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().text_xs().font_weight(gpui::FontWeight::SEMIBOLD).text_color(t.fg).child("Feed or Website URL"))
                    .child(self.add_feed_url_input.clone()),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(div().text_xs().font_weight(gpui::FontWeight::SEMIBOLD).text_color(t.fg).child("Folder / Category"))
                    .child(self.add_feed_category_input.clone())
                    .child(quick_cats),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap_2()
                    .pt_2()
                    .child(
                        div()
                            .id("cancel-add-feed")
                            .cursor_pointer()
                            .px_3()
                            .py_1p5()
                            .rounded(t.small_radius())
                            .bg(t.bg_elevated)
                            .text_xs()
                            .text_color(t.fg)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.active_modal = None;
                                this.focus_handle.focus(window, cx);
                                cx.notify();
                            }))
                            .child("Cancel"),
                    )
                    .child(
                        div()
                            .id("submit-add-feed")
                            .cursor_pointer()
                            .px_4()
                            .py_1p5()
                            .rounded(t.small_radius())
                            .bg(t.accent)
                            .text_xs()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.accent_fg)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.submit_add_feed(cx);
                            }))
                            .child(if self.add_feed_busy {
                                "Discovering…"
                            } else {
                                "Subscribe"
                            }),
                    ),
            )
    }

    fn render_settings_modal(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = self.theme.clone();

        let tab_btn = |tab: SettingsTab, label: &'static str, cx: &mut Context<Self>| {
            let active = self.settings_tab == tab;
            let t_t = self.theme.clone();
            div()
                .id(gpui::SharedString::from(format!("settings-tab-{label}")))
                .cursor_pointer()
                .px_3()
                .py_1p5()
                .rounded(t_t.small_radius())
                .bg(if active { t_t.accent } else { t_t.bg_dark })
                .text_xs()
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(if active { t_t.accent_fg } else { t_t.fg_muted })
                .hover(|s| {
                    if active {
                        s
                    } else {
                        s.bg(t_t.surface_hover).text_color(t_t.fg_bright)
                    }
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.settings_tab = tab;
                    this.settings_scroll.set_offset(gpui::point(px(0.0), px(0.0)));
                    if tab == SettingsTab::Feeds {
                        this.reload_feed_health(cx);
                    } else if tab == SettingsTab::Omarchy {
                        this.refresh_bar_plugin_status(cx);
                    }
                    cx.notify();
                }))
                .child(label)
        };

        let body = match self.settings_tab {
            SettingsTab::Reading => self.render_settings_reading_tab(cx).into_any_element(),
            SettingsTab::Feeds => div()
                .flex()
                .flex_col()
                .gap_5()
                .child(self.render_settings_signals_tab(cx))
                .child(div().w_full().h(px(1.0)).bg(t.border_subtle))
                .child(self.render_settings_data_tab(cx))
                .child(div().w_full().h(px(1.0)).bg(t.border_subtle))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2p5()
                        .child(
                            div()
                                .text_xs()
                                .font_weight(gpui::FontWeight::BOLD)
                                .text_color(t.fg_subtle)
                                .child("FEED HEALTH"),
                        )
                        .child(self.render_settings_health_tab(cx)),
                )
                .into_any_element(),
            SettingsTab::Agents => self.render_settings_agents_tab(cx).into_any_element(),
            SettingsTab::Omarchy => div()
                .flex()
                .flex_col()
                .gap_5()
                .child(self.render_settings_appearance_tab())
                .child(div().w_full().h(px(1.0)).bg(t.border_subtle))
                .child(self.render_settings_plugin_tab(cx))
                .into_any_element(),
        };

        let vp = window.viewport_size();
        let max_w = (f32::from(vp.width) - 48.0).max(360.0);
        let max_h = (f32::from(vp.height) - 48.0).max(360.0);
        let target_w: f32 = if self.settings_tab == SettingsTab::Feeds {
            860.0
        } else {
            780.0
        };
        let dialog_width = px(target_w.min(max_w));
        let dialog_height = px(660.0_f32.min(max_h));

        div()
            .id("settings-dialog")
            .on_click(|_, _, cx| cx.stop_propagation())
            .w(dialog_width)
            .h(dialog_height)
            .max_w_full()
            .max_h_full()
            .overflow_hidden()
            .p_6()
            .rounded(t.radius())
            .bg(t.modal_bg())
            .border_1()
            .border_color(t.glass_border())
            .shadow_lg()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_base()
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(t.fg_bright)
                            .child("Settings"),
                    )
                    .child(
                        div()
                            .id("close-settings")
                            .cursor_pointer()
                            .px_1p5()
                            .py_0p5()
                            .rounded(t.small_radius())
                            .text_sm()
                            .text_color(t.fg_muted)
                            .hover(|s| s.bg(t.surface_hover).text_color(t.fg_bright))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.active_modal = None;
                                this.focus_handle.focus(window, cx);
                                cx.notify();
                            }))
                            .child("✕"),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .flex_shrink_0()
                    .gap_1p5()
                    .pb_2()
                    .border_b_1()
                    .border_color(t.border_subtle)
                    .child(tab_btn(SettingsTab::Reading, "Reading & Video", cx))
                    .child(tab_btn(SettingsTab::Feeds, "Feeds & Signals", cx))
                    .child(tab_btn(SettingsTab::Agents, "✦ AI Agents", cx))
                    .child(tab_btn(SettingsTab::Omarchy, "Omarchy", cx)),
            )
            .child(
                div()
                    .id("settings-body-scroll")
                    .flex_1()
                    .min_h(px(0.0))
                    .min_w(px(0.0))
                    .overflow_y_scroll()
                    .track_scroll(&self.settings_scroll)
                    .pr_1()
                    .child(body),
            )
    }

    fn render_settings_agents_tab(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme.clone();
        let selected = self.settings.preferred_agent.clone();

        let mut agent_list = div().flex().flex_wrap().gap_2();

        // "Omarchy Default" option
        let is_default_sel = selected == "default" || selected.is_empty();
        agent_list = agent_list.child(
            div()
                .id("agent-opt-default")
                .cursor_pointer()
                .px_3()
                .py_2()
                .rounded(t.radius())
                .border_1()
                .border_color(if is_default_sel { t.accent } else { t.border_subtle })
                .bg(if is_default_sel { t.accent_soft } else { t.bg_dark })
                .on_click(cx.listener(|this, _, _, cx| {
                    this.settings.preferred_agent = "default".into();
                    let _ = this.settings.save();
                    cx.notify();
                }))
                .child(
                    div()
                        .text_xs()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(if is_default_sel { t.accent } else { t.fg_bright })
                        .child("Omarchy Default"),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(t.fg_muted)
                        .child("Follows `omarchy default agent`"),
                ),
        );

        for agent in &self.agents {
            let aid = agent.id.clone();
            let is_sel = selected == aid;
            let avail = agent.available;
            let t_a = t.clone();

            let agent_name_err = agent.name.clone();
            agent_list = agent_list.child(
                div()
                    .id(gpui::SharedString::from(format!("agent-opt-{aid}")))
                    .cursor_pointer()
                    .px_3()
                    .py_2()
                    .rounded(t_a.radius())
                    .border_1()
                    .border_color(if is_sel { t_a.accent } else { t_a.border_subtle })
                    .bg(if is_sel { t_a.accent_soft } else { t_a.bg_dark })
                    .opacity(if avail { 1.0 } else { 0.55 })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !avail {
                            this.error_message = Some(format!(
                                "{agent_name_err} is not installed on PATH — pick an installed agent"
                            ));
                            cx.notify();
                            return;
                        }
                        this.settings.preferred_agent = aid.clone();
                        let _ = this.settings.save();
                        cx.notify();
                    }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .child(
                                div()
                                    .w(px(6.0))
                                    .h(px(6.0))
                                    .rounded(px(99.0))
                                    .bg(if avail { t_a.green } else { t_a.fg_subtle }),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(if is_sel { t_a.accent } else { t_a.fg_bright })
                                    .child(agent.name.clone()),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(t_a.fg_muted)
                            .child(if agent.is_omarchy_default {
                                "Omarchy default · Installed"
                            } else if avail {
                                "Installed"
                            } else {
                                "Not installed"
                            }),
                    ),
            );
        }

        // Custom command option
        let is_custom = selected == "custom";
        agent_list = agent_list.child(
            div()
                .id("agent-opt-custom")
                .cursor_pointer()
                .px_3()
                .py_2()
                .rounded(t.radius())
                .border_1()
                .border_color(if is_custom { t.accent } else { t.border_subtle })
                .bg(if is_custom { t.accent_soft } else { t.bg_dark })
                .on_click(cx.listener(|this, _, _, cx| {
                    this.settings.preferred_agent = "custom".into();
                    let _ = this.settings.save();
                    cx.notify();
                }))
                .child(
                    div()
                        .text_xs()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(if is_custom { t.accent } else { t.fg_bright })
                        .child("Custom Command"),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(t.fg_muted)
                        .child("Any CLI with {prompt}"),
                ),
        );

        div()
            .flex()
            .flex_col()
            .gap_3p5()
            .child(
                div()
                    .text_xs()
                    .text_color(t.fg_muted)
                    .child("Choose which installed Omarchy agent powers Summaries, Daily Briefings, Feed Search, and Catalog Curation:"),
            )
            .child(agent_list)
            .when(is_custom, |el| {
                el.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(div().text_xs().font_weight(gpui::FontWeight::SEMIBOLD).text_color(t.fg).child("Custom Agent Command"))
                        .child(self.custom_agent_input.clone()),
                )
            })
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
                            .flex()
                            .flex_col()
                            .child(div().text_xs().font_weight(gpui::FontWeight::SEMIBOLD).text_color(t.fg_bright).child("Verify Agent-Discovered Feeds Live"))
                            .child(div().text_xs().text_color(t.fg_muted).child("Checks that suggested RSS/Atom URLs parse cleanly before adding.")),
                    )
                    .child(
                        div()
                            .id("toggle-verify-feeds")
                            .cursor_pointer()
                            .px_3()
                            .py_1()
                            .rounded(t.small_radius())
                            .bg(if self.settings.auto_verify_agent_feeds {
                                t.accent
                            } else {
                                t.bg_elevated
                            })
                            .text_xs()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(if self.settings.auto_verify_agent_feeds {
                                t.accent_fg
                            } else {
                                t.fg_muted
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.settings.auto_verify_agent_feeds =
                                    !this.settings.auto_verify_agent_feeds;
                                let _ = this.settings.save();
                                cx.notify();
                            }))
                            .child(if self.settings.auto_verify_agent_feeds {
                                "On"
                            } else {
                                "Off"
                            }),
                    ),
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
                            .child(div().text_xs().font_weight(gpui::FontWeight::SEMIBOLD).text_color(t.fg_bright).child("Feeds per Category (Agent Curation)"))
                            .child(div().text_xs().text_color(t.fg_muted).child("How many new feeds the agent curates per category.")),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .id("cat-count-dec")
                                    .cursor_pointer()
                                    .px_2p5()
                                    .py_0p5()
                                    .rounded(t.small_radius())
                                    .bg(t.bg_elevated)
                                    .text_xs()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.settings.catalog_feeds_per_category =
                                            this.settings.catalog_feeds_per_category.saturating_sub(1).max(3);
                                        let _ = this.settings.save();
                                        cx.notify();
                                    }))
                                    .child("−"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(t.fg_bright)
                                    .child(format!("{}", self.settings.catalog_feeds_per_category)),
                            )
                            .child(
                                div()
                                    .id("cat-count-inc")
                                    .cursor_pointer()
                                    .px_2p5()
                                    .py_0p5()
                                    .rounded(t.small_radius())
                                    .bg(t.bg_elevated)
                                    .text_xs()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.settings.catalog_feeds_per_category =
                                            (this.settings.catalog_feeds_per_category + 1).min(12);
                                        let _ = this.settings.save();
                                        cx.notify();
                                    }))
                                    .child("+"),
                            ),
                    ),
            )
    }

    fn render_settings_reading_tab(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme.clone();

        let mut view_row = div().flex().gap_1p5();
        for mode in PresentationMode::all() {
            let active = self.settings.default_view == mode;
            let t_m = t.clone();
            view_row = view_row.child(
                div()
                    .id(gpui::SharedString::from(format!("set-def-view-{}", mode.label())))
                    .cursor_pointer()
                    .px_2p5()
                    .py_1()
                    .rounded(t_m.small_radius())
                    .bg(if active { t_m.accent } else { t_m.bg_elevated })
                    .text_xs()
                    .text_color(if active { t_m.accent_fg } else { t_m.fg })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.set_view_mode(mode, cx);
                    }))
                    .child(mode.label()),
            );
        }

        let mut refresh_row = div().flex().gap_1p5();
        for (mins, label) in [(0u32, "Manual"), (5, "5m"), (15, "15m"), (30, "30m"), (60, "60m")] {
            let active = self.settings.refresh_interval_minutes == mins;
            let t_r = t.clone();
            refresh_row = refresh_row.child(
                div()
                    .id(gpui::SharedString::from(format!("set-refresh-{label}")))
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

        div()
            .flex()
            .flex_col()
            .gap_3p5()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(div().text_xs().font_weight(gpui::FontWeight::SEMIBOLD).text_color(t.fg_bright).child("Default Presentation View"))
                    .child(view_row),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(div().text_xs().font_weight(gpui::FontWeight::SEMIBOLD).text_color(t.fg_bright).child("Auto-Refresh Interval"))
                    .child(refresh_row),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(div().text_xs().font_weight(gpui::FontWeight::SEMIBOLD).text_color(t.fg_bright).child("Reader Font Size"))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .id("font-dec")
                                    .cursor_pointer()
                                    .px_2p5()
                                    .py_0p5()
                                    .rounded(t.small_radius())
                                    .bg(t.bg_elevated)
                                    .text_xs()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.settings.reader_font_size =
                                            (this.settings.reader_font_size - 1.0).max(12.0);
                                        let _ = this.settings.save();
                                        cx.notify();
                                    }))
                                    .child("A−"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(t.fg_bright)
                                    .child(format!("{}px", self.settings.reader_font_size as i32)),
                            )
                            .child(
                                div()
                                    .id("font-inc")
                                    .cursor_pointer()
                                    .px_2p5()
                                    .py_0p5()
                                    .rounded(t.small_radius())
                                    .bg(t.bg_elevated)
                                    .text_xs()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.settings.reader_font_size =
                                            (this.settings.reader_font_size + 1.0).min(24.0);
                                        let _ = this.settings.save();
                                        cx.notify();
                                    }))
                                    .child("A+"),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(div().text_xs().font_weight(gpui::FontWeight::SEMIBOLD).text_color(t.fg_bright).child("Mark Article Read on Open"))
                    .child(
                        div()
                            .id("toggle-mark-read")
                            .cursor_pointer()
                            .px_3()
                            .py_1()
                            .rounded(t.small_radius())
                            .bg(if self.settings.mark_read_on_open {
                                t.accent
                            } else {
                                t.bg_elevated
                            })
                            .text_xs()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(if self.settings.mark_read_on_open {
                                t.accent_fg
                            } else {
                                t.fg_muted
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.settings.mark_read_on_open = !this.settings.mark_read_on_open;
                                let _ = this.settings.save();
                                cx.notify();
                            }))
                            .child(if self.settings.mark_read_on_open { "On" } else { "Off" }),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(div().text_xs().font_weight(gpui::FontWeight::SEMIBOLD).text_color(t.fg_bright).child("Show Article Thumbnails & Covers"))
                    .child(
                        div()
                            .id("toggle-thumbs")
                            .cursor_pointer()
                            .px_3()
                            .py_1()
                            .rounded(t.small_radius())
                            .bg(if self.settings.show_thumbnails {
                                t.accent
                            } else {
                                t.bg_elevated
                            })
                            .text_xs()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(if self.settings.show_thumbnails {
                                t.accent_fg
                            } else {
                                t.fg_muted
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.settings.show_thumbnails = !this.settings.show_thumbnails;
                                let _ = this.settings.save();
                                if this.settings.show_thumbnails {
                                    this.prefetch_visible_images(cx);
                                }
                                cx.notify();
                            }))
                            .child(if self.settings.show_thumbnails { "On" } else { "Off" }),
                    ),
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
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.fg_bright)
                                    .child("Auto-Fetch Full Articles"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(t.fg_muted)
                                    .child("Automatically extract full web pages for truncated RSS teasers when opened."),
                            ),
                    )
                    .child(
                        div()
                            .id("toggle-auto-fetch-full")
                            .cursor_pointer()
                            .px_3()
                            .py_1()
                            .rounded(t.small_radius())
                            .bg(if self.settings.auto_fetch_full_articles {
                                t.accent
                            } else {
                                t.bg_elevated
                            })
                            .text_xs()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(if self.settings.auto_fetch_full_articles {
                                t.accent_fg
                            } else {
                                t.fg_muted
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.settings.auto_fetch_full_articles =
                                    !this.settings.auto_fetch_full_articles;
                                let _ = this.settings.save();
                                cx.notify();
                            }))
                            .child(if self.settings.auto_fetch_full_articles {
                                "On"
                            } else {
                                "Off"
                            }),
                    ),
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
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.fg_bright)
                                    .child("Reader Column Width"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(t.fg_muted)
                                    .child("Maximum editorial measure for article text."),
                            ),
                    )
                    .child({
                        let mut width_row = div().flex().gap_1p5();
                        for (w_px, label) in [(660.0f32, "Compact"), (760.0, "Editorial"), (880.0, "Wide"), (1020.0, "Full")] {
                            let active = (self.settings.reader_max_width - w_px).abs() < 30.0;
                            let t_w = t.clone();
                            width_row = width_row.child(
                                div()
                                    .id(gpui::SharedString::from(format!("reader-width-{label}")))
                                    .cursor_pointer()
                                    .px_2p5()
                                    .py_1()
                                    .rounded(t_w.small_radius())
                                    .bg(if active { t_w.accent } else { t_w.bg_elevated })
                                    .text_xs()
                                    .text_color(if active { t_w.accent_fg } else { t_w.fg })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.settings.reader_max_width = w_px;
                                        let _ = this.settings.save();
                                        cx.notify();
                                    }))
                                    .child(label),
                            );
                        }
                        width_row
                    }),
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
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.fg_bright)
                                    .child("Default to Unread Only"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(t.fg_muted)
                                    .child("Filter feed views to unread items when Omafeeds launches."),
                            ),
                    )
                    .child(
                        div()
                            .id("toggle-unread-only-default")
                            .cursor_pointer()
                            .px_3()
                            .py_1()
                            .rounded(t.small_radius())
                            .bg(if self.settings.unread_only_default {
                                t.accent
                            } else {
                                t.bg_elevated
                            })
                            .text_xs()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(if self.settings.unread_only_default {
                                t.accent_fg
                            } else {
                                t.fg_muted
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.settings.unread_only_default =
                                    !this.settings.unread_only_default;
                                let _ = this.settings.save();
                                cx.notify();
                            }))
                            .child(if self.settings.unread_only_default {
                                "On"
                            } else {
                                "Off"
                            }),
                    ),
            )
            // Video PiP Playback Mode (In-App Corner vs Separate Window)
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
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.fg_bright)
                                    .child("Video PiP Playback"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(t.fg_muted)
                                    .child("Play videos docked in a corner of Omafeeds or in a separate mpv window."),
                            ),
                    )
                    .child({
                        let mut row = div().flex().gap_1p5();
                        for mode in [VideoPipMode::EmbeddedCorner, VideoPipMode::ExternalWindow] {
                            let active = self.settings.video_pip_mode == mode;
                            let t_m = t.clone();
                            row = row.child(
                                div()
                                    .id(gpui::SharedString::from(format!(
                                        "set-pip-mode-{}",
                                        mode.label()
                                    )))
                                    .cursor_pointer()
                                    .px_2p5()
                                    .py_1()
                                    .rounded(t_m.small_radius())
                                    .bg(if active { t_m.accent } else { t_m.bg_elevated })
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(if active { t_m.accent_fg } else { t_m.fg })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.settings.video_pip_mode = mode;
                                        let _ = this.settings.save();
                                        cx.notify();
                                    }))
                                    .child(mode.label()),
                            );
                        }
                        row
                    }),
            )
            // Default Video Corner
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.fg_bright)
                                    .child("Video PiP Corner"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(t.fg_muted)
                                    .child("Choose which corner anchors the video player (also switchable live on the player)."),
                            ),
                    )
                    .child({
                        let mut row = div().flex().gap_1();
                        for corner in PipCorner::all() {
                            let active = self.settings.video_pip_corner == corner;
                            let t_c = t.clone();
                            row = row.child(
                                div()
                                    .id(gpui::SharedString::from(format!(
                                        "set-pip-corner-{}",
                                        corner.label()
                                    )))
                                    .cursor_pointer()
                                    .px_2()
                                    .py_1()
                                    .rounded(t_c.small_radius())
                                    .bg(if active { t_c.accent } else { t_c.bg_elevated })
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(if active { t_c.accent_fg } else { t_c.fg })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.set_video_pip_corner(corner, cx);
                                    }))
                                    .child(format!("{} {}", corner.glyph(), corner.label())),
                            );
                        }
                        row
                    }),
            )
    }

    fn render_settings_signals_tab(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme.clone();

        let mut mute_chips = div().flex().flex_wrap().gap_1p5();
        if self.settings.mute_keywords.is_empty() {
            mute_chips = mute_chips.child(
                div()
                    .text_xs()
                    .text_color(t.fg_subtle)
                    .child("No muted keywords yet. Example: sponsored, crypto, clickbait"),
            );
        } else {
            for (idx, kw) in self.settings.mute_keywords.iter().enumerate() {
                let kw_remove = kw.clone();
                let t_c = t.clone();
                mute_chips = mute_chips.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .px_2()
                        .py_0p5()
                        .rounded(t_c.small_radius())
                        .bg(t_c.red.opacity(0.12))
                        .border_1()
                        .border_color(t_c.red.opacity(0.35))
                        .text_xs()
                        .text_color(t_c.fg_bright)
                        .child(kw.clone())
                        .child(
                            div()
                                .id(("remove-mute", idx))
                                .cursor_pointer()
                                .px_0p5()
                                .text_color(t_c.red)
                                .hover(|s| s.opacity(0.75))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.remove_mute_keyword(&kw_remove, cx);
                                }))
                                .child("×"),
                        ),
                );
            }
        }

        let mut watch_chips = div().flex().flex_wrap().gap_1p5();
        if self.settings.watchlist_topics.is_empty() {
            watch_chips = watch_chips.child(
                div()
                    .text_xs()
                    .text_color(t.fg_subtle)
                    .child("No watchlist topics yet. Example: Rust, Hyprland, AI, Linux"),
            );
        } else {
            for (idx, topic) in self.settings.watchlist_topics.iter().enumerate() {
                let topic_remove = topic.clone();
                let t_c = t.clone();
                watch_chips = watch_chips.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .px_2()
                        .py_0p5()
                        .rounded(t_c.small_radius())
                        .bg(t_c.yellow.opacity(0.14))
                        .border_1()
                        .border_color(t_c.yellow.opacity(0.4))
                        .text_xs()
                        .text_color(t_c.fg_bright)
                        .child(format!("★ {topic}"))
                        .child(
                            div()
                                .id(("remove-watch", idx))
                                .cursor_pointer()
                                .px_0p5()
                                .text_color(t_c.yellow)
                                .hover(|s| s.opacity(0.75))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.remove_watchlist_topic(&topic_remove, cx);
                                }))
                                .child("×"),
                        ),
                );
            }
        }

        div()
            .flex()
            .flex_col()
            .gap_3p5()
            // Section 1: Keyword Mute Filters
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .p_3p5()
                    .rounded(t.radius())
                    .bg(t.bg_dark)
                    .border_1()
                    .border_color(t.border_subtle)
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
                                            .child("Keyword Mute Filters"),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(t.fg_muted)
                                            .child("Hide noisy articles from lists, Breaking News Wire, and Daily Brief."),
                                    ),
                            )
                            .when(!self.settings.mute_keywords.is_empty(), |el| {
                                el.child(
                                    div()
                                        .id("clear-mute-keywords")
                                        .cursor_pointer()
                                        .text_xs()
                                        .text_color(t.fg_subtle)
                                        .hover(|s| s.text_color(t.red))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.clear_mute_keywords(cx);
                                        }))
                                        .child("Clear all"),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(div().flex_1().child(self.mute_keyword_input.clone()))
                            .child(
                                div()
                                    .id("add-mute-keyword-btn")
                                    .cursor_pointer()
                                    .px_3()
                                    .py_1p5()
                                    .rounded(t.small_radius())
                                    .bg(t.bg_elevated)
                                    .border_1()
                                    .border_color(t.border_subtle)
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.fg_bright)
                                    .hover(|s| s.bg(t.surface_hover))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        let val = this.mute_keyword_input.read(cx).text();
                                        this.add_mute_keyword(&val, cx);
                                        this.mute_keyword_input
                                            .update(cx, |i, cx| i.clear(window, cx));
                                    }))
                                    .child("+ Mute"),
                            ),
                    )
                    .child(mute_chips),
            )
            // Section 2: Topic Watchlist Highlights
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .p_3p5()
                    .rounded(t.radius())
                    .bg(t.bg_dark)
                    .border_1()
                    .border_color(t.border_subtle)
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
                                            .child("Topic Watchlist Highlights"),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(t.fg_muted)
                                            .child("Highlight matching stories with badges in Breaking News Wire and lists."),
                                    ),
                            )
                            .when(!self.settings.watchlist_topics.is_empty(), |el| {
                                el.child(
                                    div()
                                        .id("clear-watchlist-topics")
                                        .cursor_pointer()
                                        .text_xs()
                                        .text_color(t.fg_subtle)
                                        .hover(|s| s.text_color(t.red))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.clear_watchlist_topics(cx);
                                        }))
                                        .child("Clear all"),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(div().flex_1().child(self.watchlist_topic_input.clone()))
                            .child(
                                div()
                                    .id("add-watchlist-topic-btn")
                                    .cursor_pointer()
                                    .px_3()
                                    .py_1p5()
                                    .rounded(t.small_radius())
                                    .bg(t.accent)
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.accent_fg)
                                    .hover(|s| s.opacity(0.9))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        let val = this.watchlist_topic_input.read(cx).text();
                                        this.add_watchlist_topic(&val, cx);
                                        this.watchlist_topic_input
                                            .update(cx, |i, cx| i.clear(window, cx));
                                    }))
                                    .child("+ Watch"),
                            ),
                    )
                    .child(watch_chips)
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
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(t.fg_bright)
                                            .child("Desktop Notifications on Sync (notify-send)"),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(t.fg_muted)
                                            .child("Alert via notify-send when newly synced stories match your watchlist."),
                                    ),
                            )
                            .child(
                                div()
                                    .id("toggle-watchlist-notify")
                                    .cursor_pointer()
                                    .px_3()
                                    .py_1()
                                    .rounded(t.small_radius())
                                    .bg(if self.settings.notify_watchlist_on_sync {
                                        t.accent
                                    } else {
                                        t.bg_elevated
                                    })
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(if self.settings.notify_watchlist_on_sync {
                                        t.accent_fg
                                    } else {
                                        t.fg_muted
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.settings.notify_watchlist_on_sync =
                                            !this.settings.notify_watchlist_on_sync;
                                        let _ = this.settings.save();
                                        cx.notify();
                                    }))
                                    .child(if self.settings.notify_watchlist_on_sync {
                                        "On"
                                    } else {
                                        "Off"
                                    }),
                            ),
                    ),
            )
    }

    fn render_settings_data_tab(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme.clone();
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .p_3p5()
                    .rounded(t.radius())
                    .bg(t.bg_dark)
                    .border_1()
                    .border_color(t.border_subtle)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .child(div().text_xs().font_weight(gpui::FontWeight::SEMIBOLD).text_color(t.fg_bright).child("Export Subscriptions (OPML 2.0)"))
                            .child(div().text_xs().text_color(t.fg_muted).child("Saves all feeds and folders to ~/Downloads/omafeeds-subscriptions.opml")),
                    )
                    .child(
                        div()
                            .id("export-opml-btn")
                            .cursor_pointer()
                            .px_3()
                            .py_1p5()
                            .rounded(t.small_radius())
                            .bg(t.accent)
                            .text_xs()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.accent_fg)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.export_opml_to_downloads(cx);
                            }))
                            .child("Export OPML"),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .p_3p5()
                    .rounded(t.radius())
                    .bg(t.bg_dark)
                    .border_1()
                    .border_color(t.border_subtle)
                    .child(div().text_xs().font_weight(gpui::FontWeight::SEMIBOLD).text_color(t.fg_bright).child("Import Subscriptions from OPML"))
                    .child(div().text_xs().text_color(t.fg_muted).child("Bring feeds from Feedly, Inoreader, NetNewsWire, or Google Reader exports."))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(div().flex_1().child(self.opml_path_input.clone()))
                            .child(
                                div()
                                    .id("import-opml-btn")
                                    .cursor_pointer()
                                    .px_3()
                                    .py_1p5()
                                    .rounded(t.small_radius())
                                    .bg(t.bg_elevated)
                                    .border_1()
                                    .border_color(t.border_subtle)
                                    .text_xs()
                                    .text_color(t.fg_bright)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let p = this.opml_path_input.read(cx).text();
                                        this.import_opml_from_path(p.trim(), cx);
                                    }))
                                    .child("Import"),
                            ),
                    ),
            )
    }

    fn render_settings_appearance_tab(&self) -> impl IntoElement {
        let t = self.theme.clone();
        let swatches = [
            ("BG", t.bg),
            ("Surface", t.bg_elevated),
            ("Accent", t.accent),
            ("FG", t.fg_bright),
            ("Green", t.green),
            ("Yellow", t.yellow),
            ("Magenta", t.magenta),
            ("Red", t.red),
        ];

        let mut swatch_row = div().flex().flex_wrap().gap_2();
        for (label, color) in swatches {
            swatch_row = swatch_row.child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_1()
                    .child(
                        div()
                            .w(px(44.0))
                            .h(px(28.0))
                            .rounded(t.small_radius())
                            .bg(color)
                            .border_1()
                            .border_color(t.border),
                    )
                    .child(div().text_xs().text_color(t.fg_muted).child(label)),
            );
        }

        div()
            .flex()
            .flex_col()
            .gap_3p5()
            .child(
                div()
                    .p_3p5()
                    .rounded(t.radius())
                    .bg(t.bg_dark)
                    .border_1()
                    .border_color(t.border_subtle)
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.fg_bright)
                            .child(format!("Live Omarchy Theme: {}", t.theme_name)),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(t.fg_muted)
                            .child(format!(
                                "Mode: {} · Corners: {} ({}px) · Transparency: {} · Font: {}px",
                                if t.is_light { "Light" } else { "Dark" },
                                t.corners_mode.label(),
                                t.rounding.round() as i32,
                                t.transparency_mode.label(),
                                t.base_font_size as i32
                            )),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(t.fg_subtle)
                            .child("Omafeeds watches Omarchy theme files, corner & transparency toggles, and Hyprland events to update colors, corners, and glass surfaces live."),
                    ),
            )
            .child(swatch_row)
    }

    fn render_shortcuts_modal(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme.clone();
        let pairs = [
            ("J / N / ↓", "Next article"),
            ("K / ↑", "Previous article"),
            ("P", "Play embedded video in PiP (mpv)"),
            ("M", "Toggle read / unread"),
            ("S", "Star / unstar article"),
            ("L", "Save to Read Later"),
            ("V", "Open article in browser"),
            ("F", "Fetch / toggle full article"),
            ("I", "AI summarize current article"),
            ("Z", "Toggle Focus Reading Mode"),
            ("T", "Open Morning Triage Deck (E archive, L later, S star, U undo)"),
            ("Space", "Quick-Peek drawer (or Skip in Triage)"),
            ("1 / 2 / 3 / 4", "List / Magazine / Cards / Full Post"),
            ("R", "Refresh all feeds"),
            ("Shift + A", "Mark all read in view"),
            ("/", "Focus search bar"),
            ("A", "Subscribe to new feed"),
            ("G then A / U / S", "Go to All / Unread / Starred"),
            ("G then D / B / L / R", "Go to Discover / Briefing / Storylines / Research"),
            ("Alt + ← / →", "Navigate Back / Forward"),
            ("Mouse Back / Fwd", "Navigate history / close overlay"),
            ("Right-Click", "Context menu (feeds, stories, reader)"),
            ("Middle-Click", "Open original link in browser"),
            (",", "Open Settings"),
            ("? / Esc", "Toggle shortcuts / close overlay"),
            ("Ctrl + K", "Command Palette"),
            ("Ctrl + Q", "Quit Omafeeds"),
        ];

        let mut list = div().flex().flex_col().gap_1p5();
        for (key, desc) in pairs {
            list = list.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .py_0p5()
                    .border_b_1()
                    .border_color(t.border_subtle)
                    .child(
                        div()
                            .px_2()
                            .py_0p5()
                            .rounded(t.small_radius())
                            .bg(t.bg_elevated)
                            .font_family(t.mono_font.clone())
                            .text_xs()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.accent)
                            .child(key),
                    )
                    .child(div().text_xs().text_color(t.fg).child(desc)),
            );
        }

        div()
            .id("shortcuts-dialog")
            .on_click(|_, _, cx| cx.stop_propagation())
            .w_full()
            .max_w(px(500.0))
            .max_h_full()
            .p_6()
            .rounded(t.radius())
            .bg(t.modal_bg())
            .border_1()
            .border_color(t.glass_border())
            .shadow_lg()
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
                            .text_base()
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(t.fg_bright)
                            .child("Keyboard Shortcuts (Google Reader / Feedly)"),
                    )
                    .child(
                        div()
                            .id("close-shortcuts")
                            .cursor_pointer()
                            .px_1p5()
                            .py_0p5()
                            .rounded(t.small_radius())
                            .text_sm()
                            .text_color(t.fg_muted)
                            .hover(|s| s.bg(t.surface_hover).text_color(t.fg_bright))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.active_modal = None;
                                this.focus_handle.focus(window, cx);
                                cx.notify();
                            }))
                            .child("✕"),
                    ),
            )
            .child(
                div()
                    .id("shortcuts-scroll")
                    .flex_1()
                    .min_h(px(0.0))
                    .overflow_y_scroll()
                    .pr_1()
                    .child(list),
            )
    }
}
