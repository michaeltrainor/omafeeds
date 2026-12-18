use std::time::Duration;

use anyhow::anyhow;
use gpui::{Animation, AnimationExt as _, Context, div, prelude::*, px, relative};

use crate::agent::run_research_prompt_with_schema;
use crate::investigation::{
    AuditedClaim, ClaimStatus, ExplanationFit, INVESTIGATION_JSON_SCHEMA, InvestigationDossier,
    LeadCategory, LocalArchiveContext, build_investigation_prompt, build_registry_links,
    lead_launch_url, parse_investigation_dossier,
};
use crate::theme::OmarchyTheme;
use crate::ui::app::OmafeedsApp;
use crate::ui::layout::balanced_grid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ResearchLens {
    #[default]
    Claims,
    WhoAndWhy,
    StressTest,
    WhereToLook,
    Workspace,
}

impl ResearchLens {
    pub fn all() -> [Self; 5] {
        [
            Self::Claims,
            Self::WhoAndWhy,
            Self::StressTest,
            Self::WhereToLook,
            Self::Workspace,
        ]
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Claims => "1. Claims & Receipts",
            Self::WhoAndWhy => "2. Who & Why",
            Self::StressTest => "3. Stress-Test",
            Self::WhereToLook => "4. Where to Look",
            Self::Workspace => "Map & Zine",
        }
    }
}

fn claim_colors(status: ClaimStatus, t: &OmarchyTheme) -> (gpui::Hsla, gpui::Hsla) {
    match status {
        ClaimStatus::Corroborated => (t.green, t.green.opacity(0.15)),
        ClaimStatus::SingleSource => (t.yellow, t.yellow.opacity(0.16)),
        ClaimStatus::Disputed => (t.red, t.red.opacity(0.16)),
        ClaimStatus::MissingContext => (t.orange, t.orange.opacity(0.16)),
        ClaimStatus::Opinion => (t.magenta, t.magenta.opacity(0.15)),
    }
}

fn fit_colors(fit: ExplanationFit, t: &OmarchyTheme) -> (gpui::Hsla, gpui::Hsla) {
    match fit {
        ExplanationFit::Strong => (t.green, t.green.opacity(0.16)),
        ExplanationFit::Mixed => (t.yellow, t.yellow.opacity(0.16)),
        ExplanationFit::Weak => (t.red, t.red.opacity(0.14)),
    }
}

fn lead_color(cat: LeadCategory, t: &OmarchyTheme) -> gpui::Hsla {
    match cat {
        LeadCategory::PrimarySource => t.green,
        LeadCategory::DifferentIncentive => t.cyan,
        LeadCategory::AuthorBeat => t.magenta,
        LeadCategory::RegistryCheck => t.yellow,
    }
}

impl OmafeedsApp {
    /// Refreshes the stored Investigation Dossier + instant local archive provenance context
    /// for the currently selected research project.
    pub fn reload_investigation_state(&mut self) {
        let Some(project_id) = self.selected_research_project_id else {
            self.research_dossier = None;
            self.research_local_context = LocalArchiveContext::default();
            return;
        };
        let Ok(db) = self.storage.lock() else {
            return;
        };
        self.research_dossier = db.load_investigation_dossier(project_id).unwrap_or(None);

        // Resolve the primary article for this project (explicit source, dossier link, or first linked record).
        let article_id = self
            .research_source_article_id
            .or_else(|| self.research_dossier.as_ref().and_then(|d| d.article_id))
            .or_else(|| self.research_records.iter().find_map(|r| r.article_id))
            .or(self.selected_article_id);

        if let Some(aid) = article_id {
            self.research_source_article_id = Some(aid);
            self.research_local_context = db
                .load_local_archive_context(aid, &self.subscribed_urls)
                .unwrap_or_default();
        } else {
            self.research_local_context = LocalArchiveContext::default();
        }
    }

    /// Runs the live web-grounded Investigation Dossier (Claims & Receipts, Who & Why,
    /// Red-Team Stress-Test, and Where to Look Next) on the active post.
    pub fn run_post_investigation(&mut self, cx: &mut Context<Self>) {
        if self.investigation_busy {
            return;
        }
        let Some(project_id) = self.selected_research_project_id else {
            self.error_message = Some("Select or create a research project first.".into());
            cx.notify();
            return;
        };
        let Some(article_id) = self
            .research_source_article_id
            .or_else(|| self.research_dossier.as_ref().and_then(|d| d.article_id))
            .or_else(|| self.research_records.iter().find_map(|r| r.article_id))
            .or(self.selected_article_id)
        else {
            self.error_message = Some("Open an article first, then click Investigate Post.".into());
            cx.notify();
            return;
        };

        let subscribed = self.subscribed_urls.clone();
        let storage = self.storage.clone();
        let settings = self.settings.clone();

        self.investigation_busy = true;
        self.error_message = None;
        self.status_message =
            Some("Investigating claims, writer & publisher history, and running Red-Team audit…".into());
        cx.notify();

        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let local_ctx = {
                        let db = storage
                            .lock()
                            .map_err(|_| anyhow!("database lock poisoned"))?;
                        db.load_local_archive_context(article_id, &subscribed)?
                    };
                    let prompt = build_investigation_prompt(&local_ctx)?;
                    let (agent_id, raw) = run_research_prompt_with_schema(
                        &settings,
                        &prompt,
                        Some(INVESTIGATION_JSON_SCHEMA),
                    )?;
                    let dossier = parse_investigation_dossier(
                        &raw,
                        local_ctx.source_article.as_ref(),
                        &agent_id,
                    )?;
                    {
                        let db = storage
                            .lock()
                            .map_err(|_| anyhow!("database lock poisoned"))?;
                        db.save_investigation_dossier(project_id, &dossier)?;
                    }
                    Ok::<(InvestigationDossier, LocalArchiveContext), anyhow::Error>((
                        dossier, local_ctx,
                    ))
                })
                .await;

            let _ = this.update(cx, |app, cx| {
                app.investigation_busy = false;
                match result {
                    Ok((dossier, local_ctx)) => {
                        let claim_n = dossier.claims.len();
                        let lead_n = dossier.leads.len();
                        if app.selected_research_project_id == Some(project_id) {
                            app.research_dossier = Some(dossier);
                            app.research_local_context = local_ctx;
                            app.expanded_claim_indices.clear();
                            app.expanded_claim_indices.insert(0);
                        }
                        app.error_message = None;
                        app.status_message = Some(format!(
                            "Investigation complete · {claim_n} claims audited · {lead_n} leads found"
                        ));
                    }
                    Err(err) => {
                        app.error_message = Some(format!("Investigation failed: {err}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn render_investigation_lens_bar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let t = self.theme.clone();
        let dossier = self.research_dossier.as_ref();
        let claim_count = dossier.map(|d| d.claims.len()).unwrap_or(0);
        let red_flags = dossier
            .map(|d| {
                d.adversarial.unstated_assumptions.len()
                    + d.adversarial.omitted_context.len()
                    + d.adversarial.rhetoric_flags.len()
            })
            .unwrap_or(0);
        let lead_count = dossier.map(|d| d.leads.len()).unwrap_or(0)
            + self.research_local_context.catalog_alternatives.len();
        let archive_hits = self.research_local_context.author_other_articles.len()
            + self.research_local_context.publisher_other_articles.len();

        let mut bar = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_1p5()
            .p_1()
            .rounded(t.radius())
            .bg(t.bg_dark)
            .border_1()
            .border_color(t.border_subtle);

        for lens in ResearchLens::all() {
            let active = self.research_lens == lens;
            let t_l = t.clone();
            let badge: Option<String> = match lens {
                ResearchLens::Claims if claim_count > 0 => Some(format!("{claim_count}")),
                ResearchLens::WhoAndWhy if archive_hits > 0 => Some(format!("{archive_hits}")),
                ResearchLens::StressTest if red_flags > 0 => Some(format!("{red_flags}")),
                ResearchLens::WhereToLook if lead_count > 0 => Some(format!("{lead_count}")),
                ResearchLens::Workspace if !self.research_subjects.is_empty() => {
                    Some(format!("{}", self.research_subjects.len()))
                }
                _ => None,
            };

            bar = bar.child(
                div()
                    .id(gpui::SharedString::from(format!("research-lens-{}", lens.label())))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .px_3()
                    .py_1p5()
                    .rounded(t_l.small_radius())
                    .bg(if active {
                        t_l.accent
                    } else {
                        gpui::transparent_black()
                    })
                    .text_xs()
                    .font_weight(if active {
                        gpui::FontWeight::SEMIBOLD
                    } else {
                        gpui::FontWeight::MEDIUM
                    })
                    .text_color(if active { t_l.accent_fg } else { t_l.fg_muted })
                    .hover(|s| {
                        if active {
                            s
                        } else {
                            s.bg(t_l.surface_hover).text_color(t_l.fg_bright)
                        }
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.research_lens = lens;
                        cx.notify();
                    }))
                    .child(lens.label())
                    .when_some(badge, |el, b| {
                        el.child(
                            div()
                                .px_1p5()
                                .py_0p5()
                                .rounded(t_l.small_radius())
                                .bg(if active {
                                    t_l.accent_fg.opacity(0.2)
                                } else {
                                    t_l.bg_elevated
                                })
                                .text_xs()
                                .text_color(if active { t_l.accent_fg } else { t_l.fg_subtle })
                                .child(b),
                        )
                    }),
            );
        }

        bar
    }

    pub fn render_investigation_case_header(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let t = self.theme.clone();
        let src = self.research_local_context.source_article.as_ref();
        let dossier = self.research_dossier.as_ref();

        if self.investigation_busy {
            return render_investigation_progress(&t).into_any_element();
        }

        let Some(article) = src else {
            return div()
                .w_full()
                .p_5()
                .rounded(t.radius())
                .bg(t.bg_dark)
                .border_1()
                .border_color(t.border_subtle)
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .text_sm()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(t.fg_bright)
                        .child("Start an Investigation Case File"),
                )
                .child(
                    div()
                        .text_xs()
                        .line_height(px(19.0))
                        .text_color(t.fg_muted)
                        .child("Open any article in Omafeeds and click Research (or clip paragraphs with + Clip) to audit its claims, inspect the writer and publisher's track record, run a Red-Team stress-test, and uncover primary sources."),
                )
                .into_any_element();
        };

        let art_id = article.id;
        let art_url = article.url.clone();
        let author_label = article
            .author
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("Staff / Uncredited");

        let mut card = div()
            .w_full()
            .rounded(t.radius())
            .bg(t.bg_dark)
            .border_1()
            .border_color(if dossier.is_some() {
                t.accent.opacity(0.45)
            } else {
                t.border_subtle
            })
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(
                div()
                    .w_full()
                    .h(px(3.0))
                    .rounded_t(t.inner_radius())
                    .bg(t.accent),
            );

        let mut inner = div()
            .p_5()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .px_2()
                                    .py_0p5()
                                    .rounded(t.small_radius())
                                    .bg(t.accent_soft)
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(t.accent)
                                    .child(
                                        dossier
                                            .map(|d| d.purpose_tag.clone())
                                            .unwrap_or_else(|| "CASE FILE".into()),
                                    ),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(t.fg_muted)
                                    .child(format!(
                                        "{} · By {} · {}",
                                        article.feed_title,
                                        author_label,
                                        article.published_at.format("%b %d, %Y")
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .child(
                                div()
                                    .id("inv-open-source-reader")
                                    .cursor_pointer()
                                    .px_2()
                                    .py_0p5()
                                    .rounded(t.small_radius())
                                    .bg(t.bg_elevated)
                                    .text_xs()
                                    .text_color(t.fg_muted)
                                    .hover(|s| s.bg(t.surface_hover).text_color(t.fg_bright))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.open_article_in_reader(art_id, cx);
                                    }))
                                    .child("Open Post"),
                            )
                            .child(
                                div()
                                    .id("inv-open-source-browser")
                                    .cursor_pointer()
                                    .px_2()
                                    .py_0p5()
                                    .rounded(t.small_radius())
                                    .bg(t.bg_elevated)
                                    .text_xs()
                                    .text_color(t.fg_muted)
                                    .hover(|s| s.bg(t.surface_hover).text_color(t.fg_bright))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.open_article_in_browser(&art_url, cx);
                                    }))
                                    .child("↗"),
                            ),
                    ),
            )
            .child(
                div()
                    .text_lg()
                    .font_weight(gpui::FontWeight::BOLD)
                    .line_height(px(26.0))
                    .text_color(t.fg_bright)
                    .child(article.title.clone()),
            );

        if let Some(d) = dossier {
            let (corrob, single, disputed, missing) = d.claim_counts();
            if !d.verdict_headline.is_empty() {
                inner = inner.child(
                    div()
                        .pl_3()
                        .py_1p5()
                        .border_l_2()
                        .border_color(t.accent)
                        .bg(t.accent_soft)
                        .rounded_r(t.small_radius())
                        .text_sm()
                        .line_height(px(21.0))
                        .text_color(t.fg_bright)
                        .child(d.verdict_headline.clone()),
                );
            }
            inner = inner.child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .when(corrob > 0, |row| {
                        row.child(stat_pill(format!("✓ {corrob} corroborated"), t.green, &t))
                    })
                    .when(single > 0, |row| {
                        row.child(stat_pill(format!("◔ {single} single-source"), t.yellow, &t))
                    })
                    .when(disputed > 0, |row| {
                        row.child(stat_pill(format!("✕ {disputed} disputed"), t.red, &t))
                    })
                    .when(
                        !d.agent_name.is_empty()
                            && !crate::agent::agent_supports_web_search(&d.agent_name),
                        |row| {
                            row.child(stat_pill(
                                "Model-only · no live web check".into(),
                                t.yellow,
                                &t,
                            ))
                        },
                    )
                    .when(missing > 0, |row| {
                        row.child(stat_pill(format!("⚠ {missing} missing context"), t.orange, &t))
                    })
                    .child(
                        div()
                            .text_xs()
                            .text_color(t.fg_subtle)
                            .child(format!("Audited via {}", d.agent_name)),
                    ),
            );
        } else {
            inner = inner.child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .pt_1()
                    .child(
                        div()
                            .text_xs()
                            .text_color(t.fg_muted)
                            .child("Run a lateral fact-check to break down claims, inspect writer & publisher incentives, stress-test assumptions, and surface primary sources."),
                    )
                    .child(
                        div()
                            .id("inv-run-banner-cta")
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
                                this.run_post_investigation(cx);
                            }))
                            .child("✦ Investigate Post"),
                    ),
            );
        }

        card = card.child(inner);
        card.into_any_element()
    }

    pub fn render_claims_lens(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let t = self.theme.clone();
        let mut col = div().flex().flex_col().gap_4().w_full();

        if let Some(dossier) = &self.research_dossier {
            if !dossier.claims.is_empty() {
                let mut claim_list = div().flex().flex_col().gap_2p5();
                for (idx, claim) in dossier.claims.iter().enumerate() {
                    let expanded = self.expanded_claim_indices.contains(&idx);
                    claim_list =
                        claim_list.child(self.render_claim_card(idx, claim, expanded, cx));
                }
                col = col
                    .child(section_rule("CLAIM-BY-CLAIM RECEIPTS", t.accent, &t))
                    .child(claim_list);
            }
        } else if !self.investigation_busy {
            col = col.child(empty_lens_card(
                "No claims audited yet",
                "Click \"✦ Investigate Post\" above to extract this story's 3–6 load-bearing factual claims and verify each against independent and primary sources.",
                &t,
            ));
        }

        // Clipped Highlights ("Shoebox") saved from Reader `+ Clip`
        let clips: Vec<_> = self
            .research_records
            .iter()
            .filter(|r| r.origin == "clip" && !r.quote.trim().is_empty())
            .collect();
        if !clips.is_empty() {
            let clip_count = clips.len();
            let mut clip_col = div().flex().flex_col().gap_2();
            for clip in clips {
                let art_id = clip.article_id;
                let t_c = t.clone();
                clip_col = clip_col.child(
                    div()
                        .p_3p5()
                        .rounded(t_c.radius())
                        .bg(t_c.bg_dark)
                        .border_1()
                        .border_color(t_c.border_subtle)
                        .flex()
                        .flex_col()
                        .gap_1p5()
                        .child(
                            div()
                                .pl_3()
                                .border_l_2()
                                .border_color(t_c.accent)
                                .text_sm()
                                .line_height(px(21.0))
                                .text_color(t_c.fg_bright)
                                .child(format!("“{}”", clip.quote)),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .text_xs()
                                .text_color(t_c.fg_subtle)
                                .child(clip.source_title.clone())
                                .when_some(art_id, |row, aid| {
                                    row.child(
                                        div()
                                            .id(("clip-open-art", clip.id as usize))
                                            .cursor_pointer()
                                            .text_color(t_c.accent)
                                            .hover(|s| s.opacity(0.8))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.open_article_in_reader(aid, cx);
                                            }))
                                            .child("Open source →"),
                                    )
                                }),
                        ),
                );
            }
            col = col
                .child(section_rule(
                    &format!("YOUR CLIPPED HIGHLIGHTS · {clip_count}"),
                    t.green,
                    &t,
                ))
                .child(clip_col);
        }

        col
    }

    fn render_claim_card(
        &self,
        idx: usize,
        claim: &AuditedClaim,
        expanded: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let t = self.theme.clone();
        let (fg, bg) = claim_colors(claim.status, &t);

        let mut card = div()
            .id(("inv-claim-card", idx))
            .cursor_pointer()
            .w_full()
            .p_4()
            .rounded(t.radius())
            .bg(t.bg_dark)
            .border_1()
            .border_color(if expanded {
                fg.opacity(0.6)
            } else {
                t.border_subtle
            })
            .hover(move |s| s.border_color(fg.opacity(0.75)))
            .flex()
            .flex_col()
            .gap_2p5()
            .on_click(cx.listener(move |this, _, _, cx| {
                if !this.expanded_claim_indices.remove(&idx) {
                    this.expanded_claim_indices.insert(idx);
                }
                cx.notify();
            }))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .child(
                                div()
                                    .px_2()
                                    .py_0p5()
                                    .rounded(t.small_radius())
                                    .bg(bg)
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(fg)
                                    .child(claim.status.label()),
                            )
                            .when(claim.is_load_bearing, |row| {
                                row.child(
                                    div()
                                        .px_1p5()
                                        .py_0p5()
                                        .rounded(t.small_radius())
                                        .bg(t.accent_soft)
                                        .text_xs()
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(t.accent)
                                        .child("★ Load-Bearing"),
                                )
                            }),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(t.fg_subtle)
                            .child(if expanded { "▾ Hide receipts" } else { "▸ Receipts" }),
                    ),
            )
            .child(
                div()
                    .text_sm()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .line_height(px(21.0))
                    .text_color(t.fg_bright)
                    .child(claim.claim.clone()),
            );

        if expanded {
            if !claim.verbatim_quote.is_empty() {
                card = card.child(
                    div()
                        .pl_3()
                        .py_1p5()
                        .border_l_2()
                        .border_color(t.border)
                        .bg(t.bg)
                        .rounded_r(t.small_radius())
                        .text_xs()
                        .line_height(px(18.0))
                        .text_color(t.fg_muted)
                        .child(format!("In the post: “{}”", claim.verbatim_quote)),
                );
            }
            if !claim.evidence_note.is_empty() {
                card = card.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_0p5()
                        .child(
                            div()
                                .text_xs()
                                .font_weight(gpui::FontWeight::BOLD)
                                .text_color(fg)
                                .child("WHAT INDEPENDENT / PRIMARY SOURCES SHOW"),
                        )
                        .child(
                            div()
                                .text_xs()
                                .line_height(px(19.0))
                                .text_color(t.fg)
                                .child(claim.evidence_note.clone()),
                        ),
                );
            }
            if !claim.what_would_change.is_empty() {
                card = card.child(
                    div()
                        .text_xs()
                        .line_height(px(18.0))
                        .text_color(t.fg_subtle)
                        .child(format!("What would change this: {}", claim.what_would_change)),
                );
            }
            if !claim.source_urls.is_empty() {
                let mut links = div().flex().flex_wrap().gap_1p5().pt_1();
                for (u_idx, url) in claim.source_urls.iter().enumerate() {
                    let u_open = url.clone();
                    let label = url
                        .trim_start_matches("https://")
                        .trim_start_matches("http://")
                        .split('/')
                        .next()
                        .unwrap_or("source")
                        .to_string();
                    let t_u = t.clone();
                    links = links.child(
                        div()
                            .id(("claim-src-link", idx * 16 + u_idx))
                            .cursor_pointer()
                            .px_2()
                            .py_0p5()
                            .rounded(t_u.small_radius())
                            .bg(t_u.bg_elevated)
                            .border_1()
                            .border_color(t_u.border_subtle)
                            .text_xs()
                            .text_color(t_u.accent)
                            .hover(|s| s.border_color(t_u.accent))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.open_article_in_browser(&u_open, cx);
                            }))
                            .child(format!("↗ {label}")),
                    );
                }
                card = card.child(links);
            }
        }

        card
    }

    pub fn render_who_and_why_lens(&self, wide: bool, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let t = self.theme.clone();
        let dossier = self.research_dossier.as_ref();
        let ctx = &self.research_local_context;
        let mut col = div().flex().flex_col().gap_4().w_full();

        if dossier.is_none() && ctx.source_article.is_none() {
            return col.child(
                div()
                    .w_full()
                    .p_5()
                    .rounded(t.radius())
                    .bg(t.bg_dark)
                    .border_1()
                    .border_color(t.border_subtle)
                    .text_sm()
                    .text_color(t.fg_muted)
                    .child("Open any article and click Research to inspect its writer, publisher ownership, and local archive history."),
            );
        }

        // Purpose & Trigger ("Why was this written right now?")
        if let Some(d) = dossier
            && (!d.trigger_context.is_empty() || !d.who_benefits.is_empty())
        {
            col = col.child(
                div()
                    .w_full()
                    .p_4()
                    .rounded(t.radius())
                    .bg(t.bg_dark)
                    .border_1()
                    .border_color(t.accent.opacity(0.4))
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(t.accent)
                            .child("WHY THIS WAS WRITTEN RIGHT NOW"),
                    )
                    .when(!d.trigger_context.is_empty(), |el| {
                        el.child(labeled_row("Trigger / Timing", &d.trigger_context, &t))
                    })
                    .when(!d.who_benefits.is_empty(), |el| {
                        el.child(labeled_row("Who Benefits", &d.who_benefits, &t))
                    }),
            );
        }

        // Writer Dossier Card + Local Archive Other Reporting by Author
        let writer_name = dossier
            .map(|d| d.author.name.clone())
            .filter(|s| !s.is_empty())
            .or_else(|| ctx.source_article.as_ref().and_then(|a| a.author.clone()))
            .unwrap_or_else(|| "Staff / Uncredited".into());

        let mut writer_card = div()
            .w_full()
            .h_full()
            .p_4()
            .rounded(t.radius())
            .bg(t.bg_dark)
            .border_1()
            .border_color(t.border_subtle)
            .flex()
            .flex_col()
            .gap_2p5()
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
                            .child("WRITER DOSSIER"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(t.fg_subtle)
                            .child(format!(
                                "{} other {} in archive",
                                ctx.author_other_articles.len(),
                                if ctx.author_other_articles.len() == 1 {
                                    "piece"
                                } else {
                                    "pieces"
                                }
                            )),
                    ),
            )
            .child(
                div()
                    .text_base()
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_color(t.fg_bright)
                    .child(writer_name),
            );

        if let Some(d) = dossier {
            if !d.author.role_and_beat.is_empty() {
                writer_card = writer_card.child(labeled_row("Role & Beat", &d.author.role_and_beat, &t));
            }
            if !d.author.background.is_empty() {
                writer_card = writer_card.child(labeled_row("Background", &d.author.background, &t));
            }
            if !d.author.framing_tendency.is_empty() {
                writer_card = writer_card.child(labeled_row("Typical Lens", &d.author.framing_tendency, &t));
            }
            if !d.author.affiliations_or_incentives.is_empty() {
                writer_card = writer_card.child(labeled_row(
                    "Affiliations & Incentives",
                    &d.author.affiliations_or_incentives,
                    &t,
                ));
            }
            if !d.author.reliability_note.is_empty() {
                writer_card = writer_card.child(labeled_row("Track Record", &d.author.reliability_note, &t));
            }
        } else {
            writer_card = writer_card.child(
                div()
                    .text_xs()
                    .text_color(t.fg_muted)
                    .child("Click \"✦ Investigate Post\" to gather lateral background, beat history, and affiliations for this writer."),
            );
        }

        if !ctx.author_other_articles.is_empty() {
            writer_card = writer_card
                .child(div().w_full().h(px(1.0)).bg(t.border_subtle))
                .child(
                    div()
                        .text_xs()
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(t.fg_subtle)
                        .child("OTHER REPORTING BY THIS WRITER IN YOUR ARCHIVE"),
                )
                .child(self.render_archive_article_rows(
                    "author-other",
                    &ctx.author_other_articles,
                    cx,
                ));
        }

        // Publisher & Ownership Dossier Card + Recent Feed Coverage
        let pub_name = dossier
            .map(|d| d.publisher.name.clone())
            .filter(|s| !s.is_empty())
            .or_else(|| ctx.source_article.as_ref().map(|a| a.feed_title.clone()))
            .unwrap_or_else(|| "Unknown Publisher".into());

        let mut pub_card = div()
            .w_full()
            .h_full()
            .p_4()
            .rounded(t.radius())
            .bg(t.bg_dark)
            .border_1()
            .border_color(t.border_subtle)
            .flex()
            .flex_col()
            .gap_2p5()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(t.cyan)
                            .child("PUBLISHER & OWNERSHIP"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(t.fg_subtle)
                            .child(format!(
                                "{} recent in archive",
                                ctx.publisher_other_articles.len()
                            )),
                    ),
            )
            .child(
                div()
                    .text_base()
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_color(t.fg_bright)
                    .child(pub_name),
            );

        if let Some(d) = dossier {
            if !d.publisher.ownership_and_funding.is_empty() {
                pub_card = pub_card.child(labeled_row(
                    "Owner & Funding",
                    &d.publisher.ownership_and_funding,
                    &t,
                ));
            }
            if !d.publisher.business_model.is_empty() {
                pub_card = pub_card.child(labeled_row("Business Model", &d.publisher.business_model, &t));
            }
            if !d.publisher.editorial_lens.is_empty() {
                pub_card = pub_card.child(labeled_row("Editorial Lens", &d.publisher.editorial_lens, &t));
            }
            if !d.publisher.audience_and_incentives.is_empty() {
                pub_card = pub_card.child(labeled_row(
                    "Audience & Incentives",
                    &d.publisher.audience_and_incentives,
                    &t,
                ));
            }
        } else {
            pub_card = pub_card.child(
                div()
                    .text_xs()
                    .text_color(t.fg_muted)
                    .child("Click \"✦ Investigate Post\" to inspect ownership, funding model, and editorial incentives."),
            );
        }

        if !ctx.publisher_other_articles.is_empty() {
            pub_card = pub_card
                .child(div().w_full().h(px(1.0)).bg(t.border_subtle))
                .child(
                    div()
                        .text_xs()
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(t.fg_subtle)
                        .child("RECENT COVERAGE BY THIS PUBLISHER"),
                )
                .child(self.render_archive_article_rows(
                    "pub-other",
                    &ctx.publisher_other_articles,
                    cx,
                ));
        }

        let grid = balanced_grid(
            vec![writer_card.into_any_element(), pub_card.into_any_element()],
            if wide { 2 } else { 1 },
            14.0,
        );
        col = col.child(grid);
        col
    }

    pub fn render_stress_test_lens(&self, wide: bool) -> impl IntoElement + use<> {
        let t = self.theme.clone();
        let Some(dossier) = &self.research_dossier else {
            return empty_lens_card(
                "No Red-Team Stress-Test yet",
                "Click \"✦ Investigate Post\" above to run an adversarial review: Steelman vs. Red-Team, unstated assumptions, omitted context, rhetoric flags, and Competing Explanations.",
                &t,
            )
            .into_any_element();
        };
        let adv = &dossier.adversarial;
        let mut col = div().flex().flex_col().gap_4().w_full();

        if !adv.fragility_warning.is_empty() {
            col = col.child(
                div()
                    .w_full()
                    .p_4()
                    .rounded(t.radius())
                    .bg(t.orange.opacity(0.12))
                    .border_1()
                    .border_color(t.orange.opacity(0.5))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(t.orange)
                            .child("⚠ SINGLE POINT OF FAILURE (FRAGILITY CHECK)"),
                    )
                    .child(
                        div()
                            .text_sm()
                            .line_height(px(21.0))
                            .text_color(t.fg_bright)
                            .child(adv.fragility_warning.clone()),
                    ),
            );
        }

        // Steelman vs Red-Team side-by-side
        if !adv.steelman.is_empty() || !adv.red_team.is_empty() {
            let steel = div()
                .w_full()
                .h_full()
                .p_4()
                .rounded(t.radius())
                .bg(t.green.opacity(0.08))
                .border_1()
                .border_color(t.green.opacity(0.4))
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .text_xs()
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(t.green)
                        .child("✓ STEELMAN · STRONGEST CASE FOR"),
                )
                .child(
                    div()
                        .text_sm()
                        .line_height(px(21.0))
                        .text_color(t.fg)
                        .child(adv.steelman.clone()),
                );
            let red = div()
                .w_full()
                .h_full()
                .p_4()
                .rounded(t.radius())
                .bg(t.red.opacity(0.08))
                .border_1()
                .border_color(t.red.opacity(0.45))
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .text_xs()
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(t.red)
                        .child("✕ RED-TEAM · STRONGEST CASE AGAINST"),
                )
                .child(
                    div()
                        .text_sm()
                        .line_height(px(21.0))
                        .text_color(t.fg)
                        .child(adv.red_team.clone()),
                );
            col = col.child(balanced_grid(
                vec![steel.into_any_element(), red.into_any_element()],
                if wide { 2 } else { 1 },
                14.0,
            ));
        }

        // Assumptions / Omitted Context / Rhetoric Flags
        let audit_cards = vec![
            bullet_card("UNSTATED ASSUMPTIONS", &adv.unstated_assumptions, t.yellow, &t),
            bullet_card("WHAT WAS LEFT OUT", &adv.omitted_context, t.orange, &t),
            bullet_card("METHODOLOGY & RHETORIC FLAGS", &adv.rhetoric_flags, t.red, &t),
        ];
        col = col.child(balanced_grid(
            audit_cards,
            if wide { 3 } else { 1 },
            12.0,
        ));

        // Everyday ACH — Competing Explanations
        if !adv.competing_explanations.is_empty() {
            let mut rows = div().flex().flex_col().gap_2();
            for exp in &adv.competing_explanations {
                let (fg, bg) = fit_colors(exp.fit, &t);
                rows = rows.child(
                    div()
                        .w_full()
                        .p_3p5()
                        .rounded(t.radius())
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
                                .gap_2()
                                .child(
                                    div()
                                        .text_sm()
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(t.fg_bright)
                                        .child(exp.label.clone()),
                                )
                                .child(
                                    div()
                                        .px_2()
                                        .py_0p5()
                                        .rounded(t.small_radius())
                                        .bg(bg)
                                        .text_xs()
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(fg)
                                        .child(exp.fit.label()),
                                ),
                        )
                        .child(
                            div()
                                .text_xs()
                                .line_height(px(19.0))
                                .text_color(t.fg)
                                .child(exp.summary.clone()),
                        )
                        .when(!exp.key_evidence.is_empty(), |el| {
                            el.child(
                                div()
                                    .text_xs()
                                    .text_color(t.fg_subtle)
                                    .child(format!("Key evidence: {}", exp.key_evidence)),
                            )
                        }),
                );
            }
            col = col
                .child(section_rule(
                    "COMPETING EXPLANATIONS (WHAT ELSE COULD EXPLAIN THIS?)",
                    t.cyan,
                    &t,
                ))
                .child(rows);
        }

        col.into_any_element()
    }

    pub fn render_where_to_look_lens(&self, wide: bool, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let t = self.theme.clone();
        let ctx = &self.research_local_context;
        let mut col = div().flex().flex_col().gap_4().w_full();

        // Pre-publish fact-check check if a dossier exists
        if let Some(d) = &self.research_dossier {
            let unverified = d.unverified_claim_count();
            let flag_color = if unverified == 0 { t.green } else { t.yellow };
            col = col.child(
                div()
                    .w_full()
                    .px_4()
                    .py_3()
                    .rounded(t.radius())
                    .bg(flag_color.opacity(0.10))
                    .border_1()
                    .border_color(flag_color.opacity(0.4))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .text_xs()
                            .text_color(t.fg_bright)
                            .child(if unverified == 0 {
                                "✓ Fact-check readiness: All extracted claims have independent corroboration.".to_string()
                            } else {
                                format!(
                                    "⚠ Fact-check reminder: {unverified} claim{} still rest on a single source, dispute, or missing context — check the leads below before treating this as settled.",
                                    if unverified == 1 { "" } else { "s" }
                                )
                            }),
                    ),
            );
        }

        // Categorized AI Leads
        if let Some(d) = &self.research_dossier
            && !d.leads.is_empty()
        {
            let mut lead_cards: Vec<gpui::AnyElement> = Vec::new();
            for (idx, lead) in d.leads.iter().enumerate() {
                let color = lead_color(lead.category, &t);
                let launch = lead_launch_url(&lead.url_or_query);
                let is_direct_url = lead.url_or_query.trim().starts_with("http");
                let t_l = t.clone();
                lead_cards.push(
                    div()
                        .id(("inv-lead-card", idx))
                        .cursor_pointer()
                        .w_full()
                        .h_full()
                        .p_4()
                        .rounded(t_l.radius())
                        .bg(t_l.bg_dark)
                        .border_1()
                        .border_color(t_l.border_subtle)
                        .hover(move |s| s.border_color(color).bg(t_l.bg_elevated))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.open_article_in_browser(&launch, cx);
                        }))
                        .flex()
                        .flex_col()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_1p5()
                                .child(
                                    div()
                                        .text_xs()
                                        .font_weight(gpui::FontWeight::BOLD)
                                        .text_color(color)
                                        .child(lead.category.label()),
                                )
                                .child(
                                    div()
                                        .text_sm()
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(t_l.fg_bright)
                                        .child(lead.title.clone()),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .line_height(px(18.0))
                                        .text_color(t_l.fg_muted)
                                        .child(lead.why_look.clone()),
                                ),
                        )
                        .child(
                            div()
                                .text_xs()
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(t_l.accent)
                                .child(if is_direct_url {
                                    "↗ Open primary source"
                                } else {
                                    "↗ Search lateral trail"
                                }),
                        )
                        .into_any_element(),
                );
            }
            col = col
                .child(section_rule("INVESTIGATION LEADS", t.accent, &t))
                .child(balanced_grid(lead_cards, if wide { 2 } else { 1 }, 12.0));
        }

        // Cross-outlet related stories already in user's local archive
        if !ctx.cross_outlet_related.is_empty() {
            col = col
                .child(section_rule(
                    "OTHER OUTLETS IN YOUR ARCHIVE ON THIS TOPIC",
                    t.cyan,
                    &t,
                ))
                .child(self.render_archive_article_rows(
                    "cross-outlet",
                    &ctx.cross_outlet_related,
                    cx,
                ));
        }

        // Alternative outlets in Omafeeds Newsstand catalog (1-click subscribe!)
        if !ctx.catalog_alternatives.is_empty() {
            let mut alt_cards: Vec<gpui::AnyElement> = Vec::new();
            for (idx, entry) in ctx.catalog_alternatives.iter().enumerate() {
                let norm_url = entry.url.trim().trim_end_matches('/').to_lowercase();
                let alt_norm = crate::catalog::youtube_shorts_free_url(&entry.url)
                    .map(|u| u.trim().trim_end_matches('/').to_lowercase());
                let is_sub = self.subscribed_urls.contains(&norm_url)
                    || alt_norm
                        .as_ref()
                        .is_some_and(|u| self.subscribed_urls.contains(u));
                let entry_sub = entry.clone();
                let t_a = t.clone();
                alt_cards.push(
                    div()
                        .w_full()
                        .h_full()
                        .p_3p5()
                        .rounded(t_a.radius())
                        .bg(t_a.bg_dark)
                        .border_1()
                        .border_color(t_a.border_subtle)
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .flex_1()
                                .min_w(px(0.0))
                                .gap_0p5()
                                .child(
                                    div()
                                        .text_xs()
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(t_a.fg_bright)
                                        .truncate()
                                        .child(entry.title.clone()),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(t_a.fg_muted)
                                        .truncate()
                                        .child(if entry.description.trim().is_empty() {
                                            entry.category.clone()
                                        } else {
                                            entry.description.clone()
                                        }),
                                ),
                        )
                        .child(
                            div()
                                .id(("inv-alt-sub", idx))
                                .cursor_pointer()
                                .flex_shrink_0()
                                .px_2p5()
                                .py_1()
                                .rounded(t_a.small_radius())
                                .bg(if is_sub {
                                    t_a.green.opacity(0.16)
                                } else {
                                    t_a.accent_soft
                                })
                                .text_xs()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(if is_sub { t_a.green } else { t_a.accent })
                                .hover(|s| s.opacity(0.85))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let norm = entry_sub.url.trim().trim_end_matches('/').to_lowercase();
                                    let alt = crate::catalog::youtube_shorts_free_url(&entry_sub.url)
                                        .map(|u| u.trim().trim_end_matches('/').to_lowercase());
                                    let already = this.subscribed_urls.contains(&norm)
                                        || alt.as_ref().is_some_and(|u| this.subscribed_urls.contains(u));
                                    if !already {
                                        this.subscribe_catalog_entry(entry_sub.clone(), cx);
                                    }
                                }))
                                .child(if is_sub { "✓ Following" } else { "+ Follow" }),
                        )
                        .into_any_element(),
                );
            }
            col = col
                .child(section_rule(
                    "OTHER VOICES ON THIS BEAT (NEWSSTAND CATALOG)",
                    t.green,
                    &t,
                ))
                .child(balanced_grid(alt_cards, if wide { 2 } else { 1 }, 10.0));
        }

        // Instant Public Registry Quick-Launchers
        if let Some(article) = &ctx.source_article {
            let registries = build_registry_links(
                &article.title,
                article.author.as_deref(),
                &article.feed_title,
                &article.url,
            );
            let mut reg_row = div().flex().flex_wrap().gap_2();
            for (idx, reg) in registries.into_iter().enumerate() {
                let u = reg.url.clone();
                let t_r = t.clone();
                reg_row = reg_row.child(
                    div()
                        .id(("inv-reg-link", idx))
                        .cursor_pointer()
                        .px_3()
                        .py_2()
                        .rounded(t_r.radius())
                        .bg(t_r.bg_dark)
                        .border_1()
                        .border_color(t_r.border_subtle)
                        .hover(|s| s.border_color(t_r.accent).bg(t_r.bg_elevated))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.open_article_in_browser(&u, cx);
                        }))
                        .flex()
                        .flex_col()
                        .gap_0p5()
                        .child(
                            div()
                                .text_xs()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(t_r.fg_bright)
                                .child(format!("↗ {}", reg.label)),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(t_r.fg_subtle)
                                .child(reg.subtitle),
                        ),
                );
            }
            col = col
                .child(section_rule("PUBLIC REGISTRIES & ARCHIVES", t.yellow, &t))
                .child(reg_row);
        }

        if self.research_dossier.is_none()
            && ctx.source_article.is_none()
            && ctx.cross_outlet_related.is_empty()
            && ctx.catalog_alternatives.is_empty()
        {
            col = col.child(
                div()
                    .w_full()
                    .p_5()
                    .rounded(t.radius())
                    .bg(t.bg_dark)
                    .border_1()
                    .border_color(t.border_subtle)
                    .text_sm()
                    .text_color(t.fg_muted)
                    .child("Open an article and click Research to see cross-outlet archive coverage, primary-source leads, and public registries."),
            );
        }

        col
    }

    fn render_archive_article_rows(
        &self,
        key_prefix: &'static str,
        articles: &[crate::models::Article],
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let t = self.theme.clone();
        let mut col = div().flex().flex_col().gap_1p5();
        for art in articles.iter().take(6) {
            let aid = art.id;
            let t_a = t.clone();
            col = col.child(
                div()
                    .id((key_prefix, aid as usize))
                    .cursor_pointer()
                    .px_3()
                    .py_2()
                    .rounded(t_a.small_radius())
                    .bg(t_a.bg)
                    .border_1()
                    .border_color(t_a.border_subtle)
                    .hover(|s| s.border_color(t_a.accent).bg(t_a.surface_hover))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.open_article_in_reader(aid, cx);
                    }))
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t_a.fg_bright)
                            .truncate()
                            .child(art.title.clone()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(t_a.fg_subtle)
                            .child(format!(
                                "{} · {}",
                                art.feed_title,
                                art.published_at.format("%b %d, %Y")
                            )),
                    ),
            );
        }
        col
    }
}

fn section_rule(title: &str, color: gpui::Hsla, theme: &OmarchyTheme) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap_2()
        .pt_1()
        .child(
            div()
                .text_xs()
                .font_weight(gpui::FontWeight::BOLD)
                .text_color(color)
                .child(title.to_string()),
        )
        .child(div().flex_1().h(px(1.0)).bg(theme.border_subtle))
}

fn stat_pill(label: String, color: gpui::Hsla, theme: &OmarchyTheme) -> impl IntoElement {
    div()
        .px_2()
        .py_0p5()
        .rounded(theme.small_radius())
        .bg(color.opacity(0.15))
        .text_xs()
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(color)
        .child(label)
}

fn labeled_row(label: &str, value: &str, theme: &OmarchyTheme) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap_0p5()
        .child(
            div()
                .text_xs()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(theme.fg_subtle)
                .child(label.to_string()),
        )
        .child(
            div()
                .text_xs()
                .line_height(px(19.0))
                .text_color(theme.fg)
                .child(value.to_string()),
        )
}

fn bullet_card(
    title: &str,
    items: &[String],
    accent: gpui::Hsla,
    theme: &OmarchyTheme,
) -> gpui::AnyElement {
    let mut list = div().flex().flex_col().gap_1p5();
    if items.is_empty() {
        list = list.child(
            div()
                .text_xs()
                .text_color(theme.fg_subtle)
                .child("None flagged."),
        );
    } else {
        for item in items {
            list = list.child(
                div()
                    .flex()
                    .items_start()
                    .gap_1p5()
                    .child(div().text_xs().text_color(accent).child("•"))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .text_xs()
                            .line_height(px(18.0))
                            .text_color(theme.fg)
                            .child(item.clone()),
                    ),
            );
        }
    }
    div()
        .w_full()
        .h_full()
        .p_4()
        .rounded(theme.radius())
        .bg(theme.bg_dark)
        .border_1()
        .border_color(theme.border_subtle)
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div()
                .text_xs()
                .font_weight(gpui::FontWeight::BOLD)
                .text_color(accent)
                .child(title.to_string()),
        )
        .child(list)
        .into_any_element()
}

fn empty_lens_card(title: &str, body: &str, theme: &OmarchyTheme) -> impl IntoElement {
    div()
        .w_full()
        .p_5()
        .rounded(theme.radius())
        .bg(theme.bg_dark)
        .border_1()
        .border_color(theme.border_subtle)
        .flex()
        .flex_col()
        .gap_1p5()
        .child(
            div()
                .text_sm()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(theme.fg_bright)
                .child(title.to_string()),
        )
        .child(
            div()
                .text_xs()
                .line_height(px(19.0))
                .text_color(theme.fg_muted)
                .child(body.to_string()),
        )
}

fn render_investigation_progress(theme: &OmarchyTheme) -> impl IntoElement {
    let stages = [
        "1. Extracting claims & receipts",
        "2. Lateral writer & publisher check",
        "3. Running Red-Team audit",
        "4. Finding primary leads",
    ];
    let mut chips = div().flex().flex_wrap().gap_2();
    for (idx, stage) in stages.into_iter().enumerate() {
        chips = chips.child(
            div()
                .px_2p5()
                .py_1()
                .rounded(theme.small_radius())
                .bg(theme.accent_soft)
                .text_xs()
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(theme.accent)
                .with_animation(
                    ("inv-stage-pulse", idx),
                    Animation::new(Duration::from_millis(1400))
                        .repeat()
                        .with_easing(move |t| {
                            let phase = (t + idx as f32 * 0.22) % 1.0;
                            (phase * std::f32::consts::PI).sin()
                        }),
                    |el, delta| el.opacity(0.35 + 0.65 * delta),
                )
                .child(stage),
        );
    }

    let mut shimmer = div().flex().flex_col().gap_2();
    for (idx, pct) in [0.94f32, 0.80, 0.64].into_iter().enumerate() {
        shimmer = shimmer.child(
            div()
                .h(px(8.0))
                .w(relative(pct))
                .rounded(theme.micro_radius())
                .bg(theme.accent.opacity(0.25))
                .with_animation(
                    ("inv-shimmer-bar", idx),
                    Animation::new(Duration::from_millis(1150))
                        .repeat()
                        .with_easing(move |t| {
                            let phase = (t + idx as f32 * 0.19) % 1.0;
                            (phase * std::f32::consts::PI).sin()
                        }),
                    |el, delta| el.opacity(0.22 + 0.78 * delta),
                ),
        );
    }

    div()
        .w_full()
        .p_5()
        .rounded(theme.radius())
        .bg(theme.bg_dark)
        .border_1()
        .border_color(theme.accent.opacity(0.45))
        .flex()
        .flex_col()
        .gap_3()
        .child(
            div()
                .text_sm()
                .font_weight(gpui::FontWeight::BOLD)
                .text_color(theme.fg_bright)
                .child("✦ Investigating Post — Lateral Fact-Check & Red-Team Audit"),
        )
        .child(chips)
        .child(shimmer)
}
