use std::time::Duration;

use gpui::{Animation, AnimationExt, Context, ObjectFit, div, img, prelude::*, px};

use crate::config::PipCorner;
use crate::ui::app::OmafeedsApp;

fn format_mm_ss(secs: f64) -> String {
    if !secs.is_finite() || secs <= 0.0 {
        return "0:00".into();
    }
    let total = secs.floor() as u64;
    let mins = total / 60;
    let rem = total % 60;
    if mins >= 60 {
        format!("{}:{:02}:{:02}", mins / 60, mins % 60, rem)
    } else {
        format!("{mins}:{rem:02}")
    }
}

fn anchor_to_corner<E: gpui::Styled>(el: E, corner: PipCorner, bottom_clearance: f32) -> E {
    let margin = px(18.0);
    let bottom = px(18.0 + bottom_clearance);
    match corner {
        PipCorner::TopLeft => el.top(margin).left(margin),
        PipCorner::TopRight => el.top(margin).right(margin),
        PipCorner::BottomLeft => el.bottom(bottom).left(margin),
        PipCorner::BottomRight => el.bottom(bottom).right(margin),
    }
}

impl OmafeedsApp {
    /// Renders either the embedded corner video player or the compact floating Now-Playing pill
    /// when a video is active in an external mpv window.
    pub fn render_pip_overlay(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let t = self.theme.clone();
        let corner = self.settings.video_pip_corner;
        let bottom_clearance = if self.status_message.is_some() || self.error_message.is_some() {
            34.0
        } else {
            0.0
        };

        // 1. In-app embedded corner video player
        if let Some(url) = self.embedded_video_url.clone() {
            let expanded = self.embedded_video_expanded;
            let card_w = if expanded { 560.0 } else { 416.0 };
            let frame_h = if expanded { 315.0 } else { 234.0 };
            let title = self
                .playing_video_title
                .clone()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| "Playing Video".into());
            let provider = self.playing_video_provider;
            let snap = &self.embedded_video_state;
            let progress = if snap.duration_secs > 0.5 {
                (snap.position_secs / snap.duration_secs).clamp(0.0, 1.0) as f32
            } else {
                0.0
            };

            let next_corner = corner.next_clockwise();
            let url_browser = url.clone();
            let show_overlay_always = snap.frame.is_none() || snap.paused;

            // Floating top-right hover bar over the video frame (Arc/YouTube PiP style)
            let top_window_bar = div()
                .absolute()
                .top_2()
                .right_2()
                .flex()
                .items_center()
                .gap_1()
                .p_1()
                .rounded(t.small_radius())
                .bg(gpui::black().opacity(0.68))
                .border_1()
                .border_color(gpui::white().opacity(0.14))
                .opacity(if show_overlay_always { 1.0 } else { 0.0 })
                .group_hover("pip-card-grp", |s| s.opacity(1.0))
                .child(pip_overlay_icon_btn(
                    "pip-cycle-corner",
                    "◰",
                    &t,
                    cx,
                    move |this, cx| this.set_video_pip_corner(next_corner, cx),
                ))
                .child(pip_overlay_icon_btn(
                    "pip-size-toggle",
                    if expanded { "⤡" } else { "⤢" },
                    &t,
                    cx,
                    |this, cx| this.toggle_embedded_video_size(cx),
                ))
                .child(pip_overlay_icon_btn(
                    "pip-popout",
                    "❐",
                    &t,
                    cx,
                    |this, cx| this.pop_out_embedded_video(cx),
                ))
                .child(pip_overlay_icon_btn(
                    "pip-browser",
                    "↗",
                    &t,
                    cx,
                    move |this, cx| this.open_article_in_browser(&url_browser, cx),
                ))
                .child(pip_overlay_icon_btn(
                    "pip-close",
                    "✕",
                    &t,
                    cx,
                    |this, cx| this.stop_video_pip(cx),
                ));

            let frame_surface = if let Some(frame) = snap.frame.clone() {
                div()
                    .id("embedded-pip-frame")
                    .cursor_pointer()
                    .relative()
                    .w(px(card_w))
                    .h(px(frame_h))
                    .rounded_t(t.inner_radius())
                    .overflow_hidden()
                    .bg(gpui::black())
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.toggle_embedded_video_pause(cx);
                    }))
                    .child(
                        img(frame)
                            .w(px(card_w))
                            .h(px(frame_h))
                            .rounded_t(t.inner_radius())
                            .object_fit(ObjectFit::Contain),
                    )
                    .when(snap.paused, |el| {
                        el.child(
                            div()
                                .absolute()
                                .inset_0()
                                .rounded_t(t.inner_radius())
                                .bg(gpui::black().opacity(0.32))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(
                                    div()
                                        .w(px(46.0))
                                        .h(px(46.0))
                                        .rounded(px(999.0))
                                        .bg(gpui::black().opacity(0.74))
                                        .border_2()
                                        .border_color(gpui::white().opacity(0.9))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .text_base()
                                        .text_color(gpui::white())
                                        .child("▶"),
                                ),
                        )
                    })
                    .child(top_window_bar)
                    .into_any_element()
            } else {
                div()
                    .relative()
                    .w(px(card_w))
                    .h(px(frame_h))
                    .rounded_t(t.inner_radius())
                    .bg(t.bg_darker)
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .child(
                        div()
                            .w(px(120.0))
                            .h(px(6.0))
                            .rounded(t.micro_radius())
                            .bg(t.accent)
                            .with_animation(
                                "pip-loading-shimmer",
                                Animation::new(Duration::from_millis(1100))
                                    .repeat()
                                    .with_easing(|d| (d * std::f32::consts::PI).sin()),
                                |bar, delta| bar.opacity(0.22 + 0.78 * delta),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(t.fg_muted)
                            .child(format!("Buffering {} stream…", provider.label())),
                    )
                    .child(top_window_bar)
                    .into_any_element()
            };

            // Interactive scrubbable progress bar (25 segments = 4% precision, works in all corners)
            let scrub_segments = 25usize;
            let duration_secs = snap.duration_secs;
            let filled_segments = ((progress * scrub_segments as f32).round() as usize).min(scrub_segments);
            let mut scrub_bar = div()
                .flex()
                .w_full()
                .h(px(6.0))
                .bg(t.bg_darker)
                .cursor_pointer();
            for i in 0..scrub_segments {
                let target_secs = if duration_secs > 0.5 {
                    ((i as f64 + 0.5) / scrub_segments as f64) * duration_secs
                } else {
                    0.0
                };
                let is_filled = i < filled_segments;
                let t_seg = t.clone();
                scrub_bar = scrub_bar.child(
                    div()
                        .id(("pip-scrub", i))
                        .flex_1()
                        .h_full()
                        .bg(if is_filled { t_seg.accent } else { t_seg.bg_darker })
                        .hover(|s| s.bg(t_seg.accent.opacity(0.85)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            if duration_secs > 0.5 {
                                this.seek_embedded_video_abs(target_secs, cx);
                            }
                        })),
                );
            }

            let card = anchor_to_corner(
                div()
                    .id("embedded-pip-card")
                    .group("pip-card-grp")
                    .absolute()
                    .w(px(card_w))
                    .rounded(t.radius())
                    .bg(t.modal_bg())
                    .border_1()
                    .border_color(t.glass_border())
                    .shadow_lg()
                    .flex()
                    .flex_col()
                    .on_click(|_, _, cx| cx.stop_propagation()),
                corner,
                bottom_clearance,
            )
            // Video canvas
            .child(frame_surface)
            // Scrubbable progress bar
            .child(scrub_bar)
            // Clean single-row transport + title footer
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .px_3()
                    .py_2()
                    .rounded_b(t.inner_radius())
                    .bg(t.chrome_bg())
                    // Transport controls
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .flex_shrink_0()
                            .child(pip_ctrl_btn(
                                "pip-play-pause",
                                if snap.paused { "▶" } else { "⏸" },
                                true,
                                &t,
                                cx,
                                |this, cx| this.toggle_embedded_video_pause(cx),
                            ))
                            .child(pip_ctrl_btn(
                                "pip-back-10",
                                "-10",
                                false,
                                &t,
                                cx,
                                |this, cx| this.seek_embedded_video(-10.0, cx),
                            ))
                            .child(pip_ctrl_btn(
                                "pip-fwd-10",
                                "+10",
                                false,
                                &t,
                                cx,
                                |this, cx| this.seek_embedded_video(10.0, cx),
                            ))
                            .child(pip_ctrl_btn(
                                "pip-mute",
                                if snap.muted { "🔇" } else { "🔊" },
                                false,
                                &t,
                                cx,
                                |this, cx| this.toggle_embedded_video_mute(cx),
                            )),
                    )
                    // Equalizer + title
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .flex_1()
                            .min_w(px(0.0))
                            .child(equalizer_bars(t.accent, !snap.paused, t.micro_radius()))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(t.fg_bright)
                                    .truncate()
                                    .child(title),
                            ),
                    )
                    // Time readout
                    .child(
                        div()
                            .text_xs()
                            .font_family(t.mono_font.clone())
                            .text_color(t.fg_subtle)
                            .flex_shrink_0()
                            .child(if snap.duration_secs > 0.5 {
                                format!(
                                    "{} / {}",
                                    format_mm_ss(snap.position_secs),
                                    format_mm_ss(snap.duration_secs)
                                )
                            } else {
                                format_mm_ss(snap.position_secs)
                            }),
                    ),
            );

            return Some(card.into_any_element());
        }

        // 2. External window mode: sleek Floating Now-Playing Pill
        let url = self.playing_video_url.clone()?;
        let title = self
            .playing_video_title
            .clone()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "External Video Playing".into());
        let url_browser = url.clone();

        let pill = anchor_to_corner(
            div()
                .id("external-pip-now-playing-pill")
                .absolute()
                .max_w(px(420.0))
                .px_3()
                .py_2()
                .rounded(t.radius())
                .bg(t.modal_bg())
                .border_1()
                .border_color(t.accent.opacity(0.55))
                .shadow_lg()
                .flex()
                .items_center()
                .gap_2p5()
                .on_click(|_, _, cx| cx.stop_propagation()),
            corner,
            bottom_clearance,
        )
        .child(equalizer_bars(t.accent, true, t.micro_radius()))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w(px(0.0))
                .child(
                    div()
                        .text_xs()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(t.fg_bright)
                        .truncate()
                        .child(title),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(t.fg_subtle)
                        .child(format!(
                            "Now Playing · {} · Separate Window",
                            self.playing_video_provider.label()
                        )),
                ),
        )
        .child(pip_ctrl_btn(
            "pill-dock-in-app",
            "▣ Dock",
            false,
            &t,
            cx,
            |this, cx| this.dock_external_video_in_app(cx),
        ))
        .child(pip_ctrl_btn(
            "pill-open-browser",
            "↗",
            false,
            &t,
            cx,
            move |this, cx| this.open_article_in_browser(&url_browser, cx),
        ))
        .child(pip_ctrl_btn(
            "pill-stop-video",
            "■",
            true,
            &t,
            cx,
            |this, cx| this.stop_video_pip(cx),
        ));

        Some(pill.into_any_element())
    }
}

fn pip_overlay_icon_btn(
    id: &'static str,
    glyph: &'static str,
    theme: &crate::theme::OmarchyTheme,
    cx: &mut Context<OmafeedsApp>,
    action: impl Fn(&mut OmafeedsApp, &mut Context<OmafeedsApp>) + 'static,
) -> impl IntoElement {
    let t = theme.clone();
    div()
        .id(id)
        .cursor_pointer()
        .w(px(22.0))
        .h(px(22.0))
        .flex()
        .items_center()
        .justify_center()
        .rounded(t.small_radius())
        .text_xs()
        .text_color(gpui::white().opacity(0.9))
        .hover(|s| s.bg(gpui::white().opacity(0.18)))
        .on_click(cx.listener(move |this, _, _, cx| {
            cx.stop_propagation();
            action(this, cx);
        }))
        .child(glyph)
}

fn pip_ctrl_btn(
    id: &'static str,
    label: &'static str,
    accent: bool,
    theme: &crate::theme::OmarchyTheme,
    cx: &mut Context<OmafeedsApp>,
    action: impl Fn(&mut OmafeedsApp, &mut Context<OmafeedsApp>) + 'static,
) -> impl IntoElement {
    let t = theme.clone();
    div()
        .id(id)
        .cursor_pointer()
        .px_1p5()
        .py_0p5()
        .rounded(t.small_radius())
        .bg(if accent { t.accent } else { t.bg_elevated })
        .text_xs()
        .font_weight(gpui::FontWeight::MEDIUM)
        .text_color(if accent { t.accent_fg } else { t.fg })
        .hover(move |s| {
            if accent {
                s.opacity(0.9)
            } else {
                s.bg(t.surface_hover).text_color(t.fg_bright)
            }
        })
        .on_click(cx.listener(move |this, _, _, cx| {
            action(this, cx);
        }))
        .child(label)
}

/// Three compact animated equalizer bars indicating live playback.
fn equalizer_bars(color: gpui::Hsla, active: bool, radius: gpui::Pixels) -> impl IntoElement {
    let mut row = div()
        .flex()
        .items_end()
        .gap(px(2.0))
        .h(px(12.0))
        .flex_shrink_0();
    for idx in 0..3usize {
        let base_h = [6.0f32, 10.0, 7.0][idx];
        let bar = div()
            .w(px(2.5))
            .h(px(if active { base_h } else { 4.0 }))
            .rounded(radius)
            .bg(color);
        if active {
            row = row.child(bar.with_animation(
                ("pip-eq-bar", idx),
                Animation::new(Duration::from_millis(750 + idx as u64 * 180))
                    .repeat()
                    .with_easing(move |t| {
                        let phase = (t + idx as f32 * 0.27) % 1.0;
                        (phase * std::f32::consts::PI).sin()
                    }),
                move |el, delta| el.h(px(3.0 + 9.0 * delta)),
            ));
        } else {
            row = row.child(bar.opacity(0.45));
        }
    }
    row
}
