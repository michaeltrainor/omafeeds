use std::time::Duration;

use anyhow::anyhow;
use gpui::{Animation, AnimationExt as _, Context, Window, div, prelude::*, px};

use crate::agent::{
    run_agent_prompt_with_schema, run_research_prompt, run_research_prompt_with_schema,
};
use crate::models::{NavTarget, VideoProvider};
use crate::research::{
    self, GRAPH_W, ORIGIN_READING, ORIGIN_RELATED, ORIGIN_WEB, RELATIONS,
    RESEARCH_BREAKDOWN_JSON_SCHEMA, RESEARCH_SUMMARY_JSON_SCHEMA, RESEARCH_TOPICS_JSON_SCHEMA,
    build_zine_spread, edge_samples, is_stored_link_quote, layout_nodes, research_canvas_height,
    research_draft_prompt, research_node_width, research_summary_prompt, write_infographic,
    zine_has_spread, zine_svg,
};
use crate::theme::OmarchyTheme;
use crate::ui::app::OmafeedsApp;
use crate::ui::investigation::ResearchLens;
use crate::ui::layout::{LayoutMetrics, balanced_grid};

fn is_web_page(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    lower.starts_with("https://") || lower.starts_with("http://")
}

fn kind_color(kind: &str, theme: &OmarchyTheme) -> gpui::Hsla {
    match kind {
        research::KIND_PERSON => theme.magenta,
        research::KIND_TECHNOLOGY => theme.cyan,
        research::KIND_SCIENTIFIC => theme.green,
        research::KIND_HISTORICAL => theme.yellow,
        research::KIND_MATHEMATICAL => theme.blue,
        _ => theme.accent,
    }
}

impl OmafeedsApp {
    pub fn reload_research_projects(&mut self, cx: &mut Context<Self>) {
        if let Ok(db) = self.storage.lock() {
            self.research_projects = db.list_research_projects().unwrap_or_default();
            let selected = self.selected_research_project_id;
            if let Some(project_id) = selected
                && self
                    .research_projects
                    .iter()
                    .any(|project| project.id == project_id)
            {
                match db.load_research_project(project_id) {
                    Ok(view) => {
                        self.research_clips = db.list_project_clips(project_id).unwrap_or_default();
                        self.research_subjects = view.subjects;
                        self.research_edges = view.edges;
                        self.research_records = view.records;
                        self.research_draft = view.draft;
                        self.research_summary = view.summary;
                    }
                    Err(err) => {
                        self.error_message = Some(err.to_string());
                        self.research_clips.clear();
                    }
                }
            } else {
                self.selected_research_project_id = None;
                self.research_subjects.clear();
                self.research_edges.clear();
                self.research_records.clear();
                self.research_clips.clear();
                self.research_draft = None;
                self.research_summary.clear();
                self.research_selected_subject_id = None;
            }
        }
        if self
            .research_selected_subject_id
            .is_some_and(|id| !self.research_subjects.iter().any(|subject| subject.id == id))
        {
            self.research_selected_subject_id = None;
            self.research_arm_link = false;
        }
        self.reload_investigation_state();
        cx.notify();
    }

    pub fn open_research_project(&mut self, project_id: i64, cx: &mut Context<Self>) {
        self.selected_research_project_id = Some(project_id);
        self.research_source_article_id = None;
        self.research_selected_subject_id = None;
        self.research_arm_link = false;
        self.expanded_claim_indices.clear();
        self.expanded_claim_indices.insert(0);
        if self.nav != NavTarget::Research {
            self.select_nav(NavTarget::Research, cx);
        } else {
            self.reload_research_projects(cx);
        }
    }

    pub fn create_research_project_from_input(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let title = self.research_title_input.read(cx).text().trim().to_string();
        if title.is_empty() {
            return;
        }
        let created = self
            .storage
            .lock()
            .map_err(|_| anyhow!("database lock poisoned"))
            .and_then(|db| db.create_research_project(&title));
        match created {
            Ok(project_id) => {
                self.research_title_input
                    .update(cx, |input, cx| input.clear(window, cx));
                self.status_message = Some(format!("Created research project \"{title}\""));
                self.error_message = None;
                self.open_research_project(project_id, cx);
            }
            Err(err) => {
                self.error_message = Some(err.to_string());
                cx.notify();
            }
        }
    }

    pub fn add_research_subject_from_input(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(project_id) = self.selected_research_project_id else {
            self.error_message = Some("Create a research project first".into());
            cx.notify();
            return;
        };
        let display = self.research_subject_input.read(cx).text().trim().to_string();
        let norm = research::normalize_subject(&display);
        if norm.is_empty() {
            self.error_message = Some("Enter a subject or topic first".into());
            cx.notify();
            return;
        }
        let seeds = vec![research::SubjectSeed {
            norm: norm.clone(),
            display: display.clone(),
            kind: research::KIND_TOPIC.into(),
            span: display.clone(),
        }];
        match self
            .storage
            .lock()
            .map_err(|_| anyhow!("database lock poisoned"))
            .and_then(|db| db.add_research_seeds(project_id, None, &seeds))
        {
            Ok(_) => {
                self.research_subject_input
                    .update(cx, |input, cx| input.clear(window, cx));
                self.status_message = Some(format!("Added \"{display}\""));
                self.error_message = None;
                self.reload_research_projects(cx);
                if let Some(subject_id) = self
                    .research_subjects
                    .iter()
                    .find(|subject| subject.norm == norm)
                    .map(|subject| subject.id)
                {
                    self.research_topics(Some(subject_id), cx);
                }
            }
            Err(err) => {
                self.error_message = Some(err.to_string());
                self.reload_research_projects(cx);
            }
        }
    }

    pub fn send_article_to_research(&mut self, article_id: i64, cx: &mut Context<Self>) {
        self.research_source_article_id = Some(article_id);
        let project_id = {
            let Ok(db) = self.storage.lock() else {
                self.error_message = Some("Database lock failed".into());
                cx.notify();
                return;
            };
            let article_title = db
                .get_article_by_id(article_id)
                .ok()
                .flatten()
                .map(|article| article.title)
                .unwrap_or_else(|| "Research".into());
            // Reuse an existing Case File only if it already belongs to this article
            // (so we never silently clobber an unrelated Case File).
            let existing = db
                .list_research_projects()
                .unwrap_or_default()
                .into_iter()
                .find(|p| {
                    db.load_investigation_dossier(p.id)
                        .ok()
                        .flatten()
                        .and_then(|d| d.article_id)
                        == Some(article_id)
                        || p.title.eq_ignore_ascii_case(&article_title)
                });
            if let Some(proj) = existing {
                proj.id
            } else {
                match db.create_research_project(&article_title) {
                    Ok(project_id) => project_id,
                    Err(err) => {
                        self.error_message = Some(err.to_string());
                        cx.notify();
                        return;
                    }
                }
            }
        };
        self.selected_research_project_id = Some(project_id);
        self.research_lens = ResearchLens::Claims;
        self.expanded_claim_indices.clear();
        self.expanded_claim_indices.insert(0);
        self.select_nav(NavTarget::Research, cx);
        // Set source article AFTER `select_nav(NavTarget::Research)` so right-clicking a
        // non-selected article is never overwritten by the previously selected library article.
        self.research_source_article_id = Some(article_id);
        self.reload_investigation_state();
        // Run a single focused Investigation pass if no dossier is cached yet
        // (Topics & Map can be triggered on demand from the header without firing 3 LLM calls at once).
        let already_investigated = self
            .research_dossier
            .as_ref()
            .and_then(|d| d.article_id)
            == Some(article_id);
        if !already_investigated {
            self.run_post_investigation(cx);
        }
    }

    pub fn import_saved_article_subjects(&mut self, cx: &mut Context<Self>) {
        let Some(project_id) = self.selected_research_project_id else {
            self.error_message = Some("Create a research project first".into());
            cx.notify();
            return;
        };
        let Some(article_id) = self
            .research_source_article_id
            .or(self.selected_article_id)
        else {
            self.error_message = Some("Open an article, then use Research".into());
            cx.notify();
            return;
        };
        self.begin_post_research(project_id, article_id, cx);
    }

    fn begin_post_research(&mut self, project_id: i64, article_id: i64, cx: &mut Context<Self>) {
        if self.research_busy {
            self.error_message = Some("Research is already running.".into());
            cx.notify();
            return;
        }
        self.research_source_article_id = Some(article_id);
        self.selected_research_project_id = Some(project_id);
        self.research_busy = true;
        self.research_reading = true;
        self.error_message = None;
        self.status_message = Some("Reading this post and related stories…".into());
        cx.notify();
        let storage = self.storage.clone();
        let settings = self.settings.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let prepared = {
                        let db = storage
                            .lock()
                            .map_err(|_| anyhow!("database lock poisoned"))?;
                        db.prepare_research_prompt(project_id, article_id)?
                    };
                    let (_agent_id, raw) = run_agent_prompt_with_schema(
                        &settings,
                        &prepared.prompt,
                        Some(RESEARCH_BREAKDOWN_JSON_SCHEMA),
                    )?;
                    let breakdown =
                        research::parse_research_breakdown(&raw, &prepared.allowed_ids)?;
                    let db = storage
                        .lock()
                        .map_err(|_| anyhow!("database lock poisoned"))?;
                    db.apply_research_breakdown(
                        project_id,
                        article_id,
                        &prepared.source_url,
                        &prepared.related,
                        &breakdown,
                    )?;
                    Ok::<(), anyhow::Error>(())
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.research_busy = false;
                app.research_reading = false;
                let still_selected = app.selected_research_project_id == Some(project_id);
                match result {
                    Ok(()) => {
                        app.error_message = None;
                        app.reload_research_projects(cx);
                        if still_selected {
                            app.research_topics_after_post(cx);
                        }
                    }
                    Err(err) => {
                        let count = app
                            .storage
                            .lock()
                            .ok()
                            .and_then(|db| db.import_article_subjects(project_id, article_id).ok())
                            .unwrap_or(0);
                        app.reload_research_projects(cx);
                        app.error_message = Some(format!(
                            "The model did not return topics ({err}). Placed {count} subjects from the wording of the post."
                        ));
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    pub fn refresh_living_summary(&mut self, cx: &mut Context<Self>) {
        if self.research_busy {
            return;
        }
        let Some(project_id) = self.selected_research_project_id else {
            return;
        };
        if self.research_subjects.is_empty() && self.research_summary.trim().is_empty() {
            return;
        }
        let Some(title) = self
            .research_projects
            .iter()
            .find(|project| project.id == project_id)
            .map(|project| project.title.clone())
        else {
            return;
        };
        let topics: Vec<(String, String, String)> = self
            .research_subjects
            .iter()
            .map(|subject| {
                let context = self
                    .research_records
                    .iter()
                    .find(|record| {
                        record.subject_id == subject.id
                            && record.origin == ORIGIN_READING
                            && !is_stored_link_quote(&record.quote)
                    })
                    .map(|record| record.quote.clone())
                    .unwrap_or_default();
                (subject.display.clone(), subject.kind.clone(), context)
            })
            .collect();
        let edges: Vec<(String, String, String)> = self
            .research_edges
            .iter()
            .map(|edge| {
                (
                    edge.from_display.clone(),
                    edge.relation.clone(),
                    edge.to_display.clone(),
                )
            })
            .collect();
        let quotes: Vec<(String, String, String)> = self
            .research_records
            .iter()
            .filter(|record| !is_stored_link_quote(&record.quote))
            .take(16)
            .map(|record| {
                let display = self
                    .research_subjects
                    .iter()
                    .find(|subject| subject.id == record.subject_id)
                    .map(|subject| subject.display.clone())
                    .unwrap_or_else(|| record.source_title.clone());
                (display, record.quote.clone(), record.source_url.clone())
            })
            .collect();
        let prompt = research_summary_prompt(&title, &topics, &edges, &quotes);
        let settings = self.settings.clone();
        let storage = self.storage.clone();
        self.research_busy = true;
        self.error_message = None;
        self.status_message = Some("Updating the research summary…".into());
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let (_agent_id, raw) = run_agent_prompt_with_schema(
                        &settings,
                        &prompt,
                        Some(RESEARCH_SUMMARY_JSON_SCHEMA),
                    )?;
                    let summary = research::parse_research_summary(&raw)?;
                    let db = storage
                        .lock()
                        .map_err(|_| anyhow!("database lock poisoned"))?;
                    db.set_project_summary(project_id, &summary)?;
                    Ok::<(), anyhow::Error>(())
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.research_busy = false;
                match result {
                    Ok(()) => {
                        app.status_message = Some("Updated the research summary".into());
                        app.error_message = None;
                        app.reload_research_projects(cx);
                    }
                    Err(err) => {
                        app.error_message = Some(format!("Could not update the summary: {err}"));
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    pub fn research_topics(&mut self, focus: Option<i64>, cx: &mut Context<Self>) {
        self.start_topic_research(focus, false, cx);
    }

    /// Web research after a post has been split into topics. Failure keeps those topics.
    fn research_topics_after_post(&mut self, cx: &mut Context<Self>) {
        self.start_topic_research(None, true, cx);
    }

    fn start_topic_research(
        &mut self,
        focus: Option<i64>,
        from_post: bool,
        cx: &mut Context<Self>,
    ) {
        if self.research_busy {
            self.error_message = Some("Research is already running.".into());
            cx.notify();
            return;
        }
        let Some(project_id) = self.selected_research_project_id else {
            self.error_message = Some("Create a research project first".into());
            cx.notify();
            return;
        };
        if self.research_subjects.is_empty() {
            self.error_message = Some("Add a topic before researching.".into());
            cx.notify();
            return;
        }
        if let Some(subject_id) = focus
            && !self
                .research_subjects
                .iter()
                .any(|subject| subject.id == subject_id)
        {
            self.error_message = Some("That topic is no longer in the project.".into());
            cx.notify();
            return;
        }
        let label = focus
            .and_then(|subject_id| {
                self.research_subjects
                    .iter()
                    .find(|subject| subject.id == subject_id)
                    .map(|subject| subject.display.clone())
            })
            .unwrap_or_default();
        self.research_busy = true;
        self.error_message = None;
        self.status_message = Some(if focus.is_some() {
            format!("Researching {label} on the web…")
        } else {
            "Researching these topics on the web…".into()
        });
        cx.notify();
        let storage = self.storage.clone();
        let settings = self.settings.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let prepared = {
                        let db = storage
                            .lock()
                            .map_err(|_| anyhow!("database lock poisoned"))?;
                        db.prepare_topic_research(project_id, focus)?
                    };
                    let (_agent_id, raw) = run_research_prompt_with_schema(
                        &settings,
                        &prepared.prompt,
                        Some(RESEARCH_TOPICS_JSON_SCHEMA),
                    )?;
                    let research = research::parse_topic_research(
                        &raw,
                        &prepared.topics,
                        &prepared.links,
                    )?;
                    let db = storage
                        .lock()
                        .map_err(|_| anyhow!("database lock poisoned"))?;
                    db.apply_topic_research_scoped(project_id, &research, focus.is_none())?;
                    Ok::<(), anyhow::Error>(())
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.research_busy = false;
                match result {
                    Ok(()) => {
                        app.status_message = Some("Stored web research for these topics".into());
                        app.error_message = None;
                        app.reload_research_projects(cx);
                    }
                    Err(err) => {
                        app.error_message = Some(if from_post {
                            format!("Topics are in the project, but web research failed ({err}).")
                        } else {
                            format!("Could not research these topics ({err}).")
                        });
                        app.reload_research_projects(cx);
                    }
                }
            });
        })
        .detach();
    }

    pub fn click_research_subject(&mut self, subject_id: i64, cx: &mut Context<Self>) {
        let Some(project_id) = self.selected_research_project_id else {
            return;
        };
        if self.research_arm_link
            && let Some(from_id) = self.research_selected_subject_id
            && from_id != subject_id
        {
            let relation = self.research_relation.clone();
            let linked = self
                .storage
                .lock()
                .map_err(|_| anyhow!("database lock poisoned"))
                .and_then(|db| db.add_project_edge(project_id, from_id, subject_id, &relation));
            match linked {
                Ok(_) => {
                    self.status_message = Some(format!("Linked topics with \"{relation}\""));
                    self.error_message = None;
                    self.research_arm_link = false;
                    self.reload_research_projects(cx);
                    self.research_topics(Some(from_id), cx);
                }
                Err(err) => {
                    self.error_message = Some(err.to_string());
                    self.reload_research_projects(cx);
                }
            }
            return;
        }
        self.research_selected_subject_id = Some(subject_id);
        cx.notify();
    }

    pub fn remove_research_subject(&mut self, subject_id: i64, cx: &mut Context<Self>) {
        let Some(project_id) = self.selected_research_project_id else {
            return;
        };
        let remaining = self
            .research_subjects
            .iter()
            .filter(|subject| subject.id != subject_id)
            .count();
        if let Ok(db) = self.storage.lock() {
            let _ = db.remove_project_subject(project_id, subject_id);
            if remaining == 0 {
                let _ = db.set_project_summary(project_id, "");
            }
        }
        if self.research_selected_subject_id == Some(subject_id) {
            self.research_selected_subject_id = None;
            self.research_arm_link = false;
        }
        self.reload_research_projects(cx);
        self.refresh_living_summary(cx);
    }

    pub fn delete_research_edge(&mut self, edge_id: i64, cx: &mut Context<Self>) {
        if let Ok(db) = self.storage.lock() {
            let _ = db.delete_project_edge(edge_id);
        }
        self.reload_research_projects(cx);
        self.refresh_living_summary(cx);
    }

    pub fn delete_selected_research_project(&mut self, cx: &mut Context<Self>) {
        let Some(project_id) = self.selected_research_project_id else {
            return;
        };
        if let Ok(db) = self.storage.lock() {
            let _ = db.delete_research_project(project_id);
        }
        self.selected_research_project_id = None;
        self.status_message = Some("Deleted the research project".into());
        self.reload_research_projects(cx);
    }

    pub fn save_project_reference_links(&mut self, cx: &mut Context<Self>) {
        let Some(project_id) = self.selected_research_project_id else {
            return;
        };
        let saved = self
            .storage
            .lock()
            .map_err(|_| anyhow!("database lock poisoned"))
            .and_then(|db| db.save_reference_links(project_id));
        match saved {
            Ok(count) => {
                self.status_message = Some(format!("Saved {count} reference links"));
                self.error_message = None;
            }
            Err(err) => self.error_message = Some(err.to_string()),
        }
        self.reload_research_projects(cx);
    }

    pub fn fetch_selected_wikipedia(&mut self, cx: &mut Context<Self>) {
        if self.research_busy {
            return;
        }
        let Some(subject_id) = self.research_selected_subject_id else {
            self.error_message = Some("Select a subject first".into());
            cx.notify();
            return;
        };
        let Some(display) = self
            .research_subjects
            .iter()
            .find(|subject| subject.id == subject_id)
            .map(|subject| subject.display.clone())
        else {
            return;
        };
        if let Ok(db) = self.storage.lock()
            && let Ok(Some(record)) = db.wikipedia_record(subject_id)
            && research::wikipedia_is_fresh(&record.retrieved_at, chrono::Utc::now())
        {
            self.status_message = Some("The Wikipedia extract is already stored".into());
            cx.notify();
            return;
        }
        self.research_busy = true;
        self.error_message = None;
        self.status_message = Some(format!("Fetching Wikipedia for {display}…"));
        cx.notify();
        let storage = self.storage.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let summary = research::fetch_wikipedia_summary(&display)?;
                    let db = storage
                        .lock()
                        .map_err(|_| anyhow!("database lock poisoned"))?;
                    db.save_wikipedia_record(subject_id, &summary)?;
                    Ok::<(), anyhow::Error>(())
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.research_busy = false;
                match result {
                    Ok(()) => {
                        app.status_message = Some("Stored the Wikipedia extract".into());
                        app.error_message = None;
                        app.reload_research_projects(cx);
                        app.refresh_living_summary(cx);
                    }
                    Err(err) => {
                        app.error_message = Some(format!("Wikipedia lookup failed: {err}"));
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    pub fn draft_research_project(&mut self, cx: &mut Context<Self>) {
        if self.research_busy {
            return;
        }
        let Some(project_id) = self.selected_research_project_id else {
            return;
        };
        let Some(title) = self
            .research_projects
            .iter()
            .find(|project| project.id == project_id)
            .map(|project| project.title.clone())
        else {
            return;
        };
        if self.research_subjects.is_empty() {
            self.error_message = Some("Add subjects before drafting".into());
            cx.notify();
            return;
        }
        let subjects: Vec<(String, String)> = self
            .research_subjects
            .iter()
            .map(|subject| (subject.display.clone(), subject.kind.clone()))
            .collect();
        let edges: Vec<(String, String, String)> = self
            .research_edges
            .iter()
            .map(|edge| {
                (
                    edge.from_display.clone(),
                    edge.relation.clone(),
                    edge.to_display.clone(),
                )
            })
            .collect();
        let quotes: Vec<(String, String, String)> = self
            .research_records
            .iter()
            .filter(|record| !is_stored_link_quote(&record.quote))
            .take(12)
            .map(|record| {
                let display = self
                    .research_subjects
                    .iter()
                    .find(|subject| subject.id == record.subject_id)
                    .map(|subject| subject.display.clone())
                    .unwrap_or_else(|| record.source_title.clone());
                (display, record.quote.clone(), record.source_url.clone())
            })
            .collect();
        let prompt = research_draft_prompt(&title, &subjects, &edges, &quotes);
        let settings = self.settings.clone();
        let storage = self.storage.clone();
        self.research_busy = true;
        self.error_message = None;
        self.status_message = Some(format!(
            "Drafting \"{title}\" with {}…",
            self.active_agent_label()
        ));
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let (agent_id, body) = run_research_prompt(&settings, &prompt)?;
                    let db = storage
                        .lock()
                        .map_err(|_| anyhow!("database lock poisoned"))?;
                    db.save_project_draft(project_id, &body, &agent_id)?;
                    Ok::<String, anyhow::Error>(agent_id)
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.research_busy = false;
                match result {
                    Ok(agent_id) => {
                        app.status_message = Some(format!("Saved a research draft from {agent_id}"));
                        app.error_message = None;
                        app.reload_research_projects(cx);
                    }
                    Err(err) => {
                        app.error_message = Some(format!("Research draft failed: {err}"));
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    pub fn export_research_infographic(&mut self, cx: &mut Context<Self>) {
        let Some(project_id) = self.selected_research_project_id else {
            return;
        };
        let Some(title) = self
            .research_projects
            .iter()
            .find(|project| project.id == project_id)
            .map(|project| project.title.clone())
        else {
            return;
        };
        let quotes = zine_quotes(&self.research_records);
        let spread = build_zine_spread(
            &title,
            &self.research_summary,
            &self.research_subjects,
            &self.research_edges,
            &quotes,
        );
        let svg = zine_svg(&spread);
        match write_infographic(project_id, &svg) {
            Ok(path) => {
                self.status_message = Some(format!("Wrote the zine to {}", path.display()));
                self.error_message = None;
            }
            Err(err) => self.error_message = Some(err.to_string()),
        }
        cx.notify();
    }

    pub fn render_research_view(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = self.theme.clone();
        let layout = LayoutMetrics::from_window(window, self.focus_mode);
        let split_overview = layout.research_split_overview();
        let split_map = layout.research_split_map();
        let topic_cols = layout.research_topic_columns();
        let zine_cols = layout.research_zine_columns();
        let companion_width = (layout.research_canvas_width() * 0.34).clamp(320.0, 420.0).round();
        let projects = self.research_projects.clone();
        let selected_project = self.selected_research_project_id;
        let nodes = layout_nodes(&self.research_subjects);
        let edges = self.research_edges.clone();
        let records = self.research_records.clone();
        let clips = self.research_clips.clone();
        let subjects = self.research_subjects.clone();
        let summary = self.research_summary.clone();
        let selected_subject = self.research_selected_subject_id;
        let relation = self.research_relation.clone();
        let armed = self.research_arm_link;
        let busy = self.research_busy;
        let reading = self.research_reading;
        let researching_web = busy
            && !reading
            && self
                .status_message
                .as_deref()
                .is_some_and(|text| text.starts_with("Researching"));
        let draft = self.research_draft.clone();

        let mut project_col = div().flex().flex_col().gap_1();
        for project in &projects {
            let project_id = project.id;
            let active = selected_project == Some(project_id);
            let row_theme = theme.clone();
            project_col = project_col.child(
                div()
                    .id(("research-project", project_id as usize))
                    .cursor_pointer()
                    .px_2()
                    .py_1()
                    .rounded(row_theme.small_radius())
                    .bg(if active {
                        row_theme.accent_soft
                    } else {
                        gpui::transparent_black()
                    })
                    .text_xs()
                    .text_color(if active {
                        row_theme.accent
                    } else {
                        row_theme.fg
                    })
                    .hover(|style| style.bg(row_theme.surface_hover))
                    .text_ellipsis()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.open_research_project(project_id, cx);
                    }))
                    .child(project.title.clone()),
            );
        }

        let mut graph = div()
            .id("research-graph")
            .relative()
            .w(px(GRAPH_W))
            .h(px(research_canvas_height(nodes.len())))
            .bg(theme.bg)
            .rounded(theme.radius())
            .border_1()
            .border_color(theme.border_subtle);
        for edge in &edges {
            let Some(from) = nodes.iter().find(|node| node.subject_id == edge.from_subject_id)
            else {
                continue;
            };
            let Some(to) = nodes.iter().find(|node| node.subject_id == edge.to_subject_id) else {
                continue;
            };
            for (index, (x, y)) in edge_samples(from.x, from.y, to.x, to.y).into_iter().enumerate()
            {
                graph = graph.child(
                    div()
                        .id(("research-dot", edge.id as usize * 64 + index))
                        .absolute()
                        .left(px(x - 2.0))
                        .top(px(y - 2.0))
                        .w(px(4.0))
                        .h(px(4.0))
                        .rounded(px(2.0))
                        .bg(theme.fg_subtle),
                );
            }
        }
        let node_w = research_node_width(nodes.len());
        for node in &nodes {
            let subject_id = node.subject_id;
            let color = kind_color(&node.kind, &theme);
            let active = selected_subject == Some(subject_id);
            let node_theme = theme.clone();
            graph = graph.child(
                div()
                    .id(("research-node", subject_id as usize))
                    .absolute()
                    .left(px(node.x - node_w / 2.0))
                    .top(px(node.y - 14.0))
                    .w(px(node_w))
                    .h(px(28.0))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .justify_center()
                    .px_2()
                    .rounded(node_theme.small_radius())
                    .bg(if active { color.opacity(0.28) } else { color.opacity(0.16) })
                    .border_1()
                    .border_color(if active { color } else { color.opacity(0.45) })
                    .text_xs()
                    .text_color(node_theme.fg_bright)
                    .text_ellipsis()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.click_research_subject(subject_id, cx);
                    }))
                    .child(node.display.clone()),
            );
        }

        let mut edge_col = div().flex().flex_col().gap_1();
        for edge in &edges {
            let edge_id = edge.id;
            let edge_theme = theme.clone();
            let mut label_col = div()
                .flex()
                .flex_col()
                .gap_0p5()
                .min_w(px(0.0))
                .flex_1()
                .child(
                    div()
                        .text_xs()
                        .text_color(edge_theme.fg_muted)
                        .child(format!(
                            "{} — {} — {}",
                            edge.from_display, edge.relation, edge.to_display
                        )),
                );
            if !edge.note.trim().is_empty() {
                label_col = label_col.child(
                    div()
                        .text_xs()
                        .text_color(edge_theme.fg_muted)
                        .whitespace_normal()
                        .child(edge.note.clone()),
                );
            }
            edge_col = edge_col.child(
                div()
                    .flex()
                    .items_start()
                    .justify_between()
                    .gap_2()
                    .child(label_col)
                    .child(
                        div()
                            .id(("research-edge-delete", edge_id as usize))
                            .cursor_pointer()
                            .text_xs()
                            .text_color(edge_theme.fg_subtle)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.delete_research_edge(edge_id, cx);
                            }))
                            .child("remove"),
                    ),
            );
        }

        let mut topic_cards: Vec<gpui::AnyElement> = Vec::with_capacity(subjects.len());
        for subject in &subjects {
            let subject_id = subject.id;
            let color = kind_color(&subject.kind, &theme);
            let active = selected_subject == Some(subject_id);
            let card_theme = theme.clone();
            let note = subject.note.trim().to_string();
            let reading: Vec<_> = records
                .iter()
                .filter(|record| {
                    record.subject_id == subject_id
                        && record.origin == ORIGIN_READING
                        && !is_stored_link_quote(&record.quote)
                })
                .cloned()
                .collect();
            let related: Vec<_> = records
                .iter()
                .filter(|record| {
                    record.subject_id == subject_id
                        && record.origin == ORIGIN_RELATED
                        && !is_stored_link_quote(&record.quote)
                })
                .cloned()
                .collect();
            let web: Vec<_> = records
                .iter()
                .filter(|record| {
                    record.subject_id == subject_id
                        && record.origin == ORIGIN_WEB
                        && is_web_page(&record.source_url)
                        && !is_stored_link_quote(&record.quote)
                })
                .cloned()
                .collect();
            let others: Vec<_> = records
                .iter()
                .filter(|record| {
                    record.subject_id == subject_id
                        && record.origin != ORIGIN_READING
                        && record.origin != ORIGIN_RELATED
                        && record.origin != ORIGIN_WEB
                        && !is_stored_link_quote(&record.quote)
                })
                .take(3)
                .cloned()
                .collect();
            let mut body = div().flex().flex_col().gap_2();
            if note.is_empty()
                && reading.is_empty()
                && related.is_empty()
                && web.is_empty()
                && others.is_empty()
            {
                body = body.child(
                    div()
                        .text_xs()
                        .text_color(card_theme.fg_subtle)
                        .child("Web research for this topic has not been stored yet."),
                );
            }
            if !note.is_empty() {
                body = body.child(
                    div()
                        .text_xs()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(card_theme.accent)
                        .child("From the web"),
                );
                body = body.child(
                    div()
                        .text_sm()
                        .line_height(px(22.0))
                        .text_color(card_theme.fg)
                        .whitespace_normal()
                        .child(note.clone()),
                );
            }
            if !reading.is_empty() && !note.is_empty() {
                body = body.child(
                    div()
                        .text_xs()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(card_theme.accent)
                        .child("From the post"),
                );
            }
            for record in &reading {
                body = body.child(
                    div()
                        .text_sm()
                        .line_height(px(22.0))
                        .text_color(card_theme.fg)
                        .whitespace_normal()
                        .child(record.quote.clone()),
                );
            }
            for record in &related {
                let article_id = record.article_id;
                let url = record.source_url.clone();
                let row_theme = card_theme.clone();
                body = body.child(
                    div()
                        .id(("research-related", record.id as usize))
                        .cursor_pointer()
                        .mt_1()
                        .pl_3()
                        .py_1()
                        .border_l_2()
                        .border_color(row_theme.accent.opacity(0.7))
                        .hover(|style| style.bg(row_theme.surface_hover))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            if let Some(article_id) = article_id {
                                this.open_article_in_reader(article_id, cx);
                            } else {
                                this.open_article_in_browser(&url, cx);
                            }
                        }))
                        .child(
                            div()
                                .text_xs()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(row_theme.accent)
                                .child(record.source_title.clone()),
                        )
                        .child(
                            div()
                                .text_xs()
                                .line_height(px(18.0))
                                .text_color(row_theme.fg_muted)
                                .whitespace_normal()
                                .child(record.quote.clone()),
                        ),
                );
            }
            for edge in &edges {
                if edge.note.trim().is_empty() {
                    continue;
                }
                let other = if edge.from_subject_id == subject_id {
                    edge.to_display.as_str()
                } else if edge.to_subject_id == subject_id {
                    edge.from_display.as_str()
                } else {
                    continue;
                };
                body = body.child(
                    div()
                        .text_xs()
                        .text_color(card_theme.fg_muted)
                        .whitespace_normal()
                        .child(format!(
                            "{} {}: {}",
                            edge.relation,
                            other,
                            edge.note.trim()
                        )),
                );
            }
            for record in &web {
                let url = record.source_url.clone();
                let row_theme = card_theme.clone();
                body = body.child(
                    div()
                        .id(("research-web", record.id as usize))
                        .cursor_pointer()
                        .px_2()
                        .py_1()
                        .rounded(row_theme.small_radius())
                        .bg(row_theme.bg_dark)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.open_article_in_browser(&url, cx);
                        }))
                        .child(
                            div()
                                .text_xs()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(row_theme.accent)
                                .child(record.source_title.clone()),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(row_theme.fg_muted)
                                .whitespace_normal()
                                .child(record.quote.clone()),
                        ),
                );
            }
            for record in &others {
                let url = record.source_url.clone();
                let row_theme = card_theme.clone();
                body = body.child(
                    div()
                        .id(("research-source", record.id as usize))
                        .cursor_pointer()
                        .px_2()
                        .py_1()
                        .rounded(row_theme.small_radius())
                        .bg(row_theme.bg_dark)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.open_article_in_browser(&url, cx);
                        }))
                        .child(
                            div()
                                .text_xs()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(row_theme.cyan)
                                .child(format!("{} · {}", record.origin, record.source_title)),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(row_theme.fg_muted)
                                .whitespace_normal()
                                .child(record.quote.clone()),
                        ),
                );
            }
            topic_cards.push(
                div()
                    .id(("research-topic", subject_id as usize))
                    .cursor_pointer()
                    .w_full()
                    .h_full()
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .rounded(card_theme.radius())
                    .bg(if active {
                        color.opacity(0.10)
                    } else {
                        card_theme.bg_elevated
                    })
                    .border_1()
                    .border_color(if active {
                        color.opacity(0.8)
                    } else {
                        card_theme.border_subtle
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.click_research_subject(subject_id, cx);
                    }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .w(px(8.0))
                                    .h(px(8.0))
                                    .rounded(px(4.0))
                                    .bg(color)
                                    .flex_shrink_0(),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .text_sm()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(card_theme.fg_bright)
                                    .text_ellipsis()
                                    .child(subject.display.clone()),
                            )
                            .child(
                                div()
                                    .px_2()
                                    .py_0p5()
                                    .rounded(card_theme.small_radius())
                                    .bg(color.opacity(0.16))
                                    .text_xs()
                                    .text_color(color)
                                    .child(subject.kind.clone()),
                            )
                            .child(
                                div()
                                    .id(("research-topic-wiki", subject_id as usize))
                                    .cursor_pointer()
                                    .px_2()
                                    .py_0p5()
                                    .rounded(card_theme.small_radius())
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(card_theme.fg_muted)
                                    .hover(|style| {
                                        style
                                            .bg(card_theme.surface_hover)
                                            .text_color(card_theme.fg_bright)
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.research_selected_subject_id = Some(subject_id);
                                        this.fetch_selected_wikipedia(cx);
                                    }))
                                    .child(if busy { "Working…" } else { "Wikipedia" }),
                            )
                            .child(
                                div()
                                    .id(("research-topic-remove", subject_id as usize))
                                    .cursor_pointer()
                                    .px_2()
                                    .py_0p5()
                                    .rounded(card_theme.small_radius())
                                    .text_xs()
                                    .text_color(card_theme.fg_subtle)
                                    .hover(|style| {
                                        style
                                            .bg(card_theme.surface_hover)
                                            .text_color(card_theme.red)
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.remove_research_subject(subject_id, cx);
                                    }))
                                    .child("Remove"),
                            ),
                    )
                    .child(body)
                    .into_any_element(),
            );
        }
        let topic_grid = balanced_grid(topic_cards, topic_cols, 14.0);

        let mut summary_body = div().flex().flex_col().gap_2();
        let paragraphs: Vec<String> = summary
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(str::to_string)
            .collect();
        if paragraphs.is_empty() {
            let (title, detail) = if reading {
                (
                    "Reading the post",
                    "Topics and the summary will land here when the model finishes.",
                )
            } else if researching_web {
                (
                    "Researching on the web",
                    "Looking up each topic, and the links between them.",
                )
            } else if selected_project.is_some() && !subjects.is_empty() {
                (
                    "Summary not written yet",
                    "Read this post again. These topics are only a first pass from the wording.",
                )
            } else if selected_project.is_some() {
                (
                    "This project is empty",
                    "Open a post and choose Research, or use Read this post above.",
                )
            } else {
                (
                    "Start from a post",
                    "Open a story, then choose Research. Topics, related stories, and a summary land here.",
                )
            };
            summary_body = summary_body.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .py_2()
                    .when(reading || researching_web, |parent| {
                        parent.child(research_activity_meter(theme.accent, theme.micro_radius()))
                    })
                    .child(
                        div()
                            .text_lg()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(theme.fg_bright)
                            .child(title),
                    )
                    .child(
                        div()
                            .text_sm()
                            .line_height(px(22.0))
                            .text_color(theme.fg_muted)
                            .whitespace_normal()
                            .child(detail),
                    ),
            );
        } else {
            if reading || researching_web {
                let label = if reading {
                    "Reading the post"
                } else {
                    "Researching on the web"
                };
                summary_body = summary_body.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(research_activity_meter(theme.accent, theme.micro_radius()))
                        .child(
                            div()
                                .text_sm()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(theme.accent)
                                .child(label),
                        ),
                );
            }
            for paragraph in paragraphs {
                summary_body = summary_body.child(
                    div()
                        .text_sm()
                        .line_height(px(22.0))
                        .text_color(theme.fg)
                        .whitespace_normal()
                        .child(paragraph),
                );
            }
        }

        let mut relation_row = div().flex().flex_wrap().gap_1();
        for (index, name) in RELATIONS.iter().enumerate() {
            let active = relation == *name;
            let chip_theme = theme.clone();
            let chosen = (*name).to_string();
            relation_row = relation_row.child(
                div()
                    .id(("research-rel", index))
                    .cursor_pointer()
                    .px_2()
                    .py_0p5()
                    .rounded(chip_theme.small_radius())
                    .bg(if active {
                        chip_theme.accent_soft
                    } else {
                        chip_theme.bg_elevated
                    })
                    .text_xs()
                    .text_color(if active {
                        chip_theme.accent
                    } else {
                        chip_theme.fg_muted
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.research_relation = chosen.clone();
                        cx.notify();
                    }))
                    .child(*name),
            );
        }

        let mut watch_col = div().flex().flex_col().gap_2();
        for (index, clip) in clips.iter().enumerate() {
            let clip_url = clip.url.clone();
            let clip_title = clip.title.clone();
            let provider = clip.provider;
            let play_url = clip_url.clone();
            let play_title = clip_title.clone();
            let browser_url = clip_url.clone();
            let playing = self.playing_video_url.as_deref() == Some(clip.url.as_str());
            let row_theme = theme.clone();
            let provider_color = match provider {
                VideoProvider::YouTube => row_theme.red,
                VideoProvider::Vimeo => row_theme.cyan,
                VideoProvider::PeerTube => row_theme.orange,
                VideoProvider::Direct => row_theme.accent,
            };
            watch_col = watch_col.child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .p_3()
                    .rounded(row_theme.radius())
                    .bg(row_theme.bg_elevated)
                    .border_1()
                    .border_color(if playing {
                        row_theme.accent
                    } else {
                        row_theme.border_subtle
                    })
                    .child(
                        div()
                            .id(("research-clip-play", index))
                            .cursor_pointer()
                            .w(px(36.0))
                            .h(px(36.0))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(18.0))
                            .bg(if playing {
                                row_theme.accent
                            } else {
                                provider_color
                            })
                            .text_sm()
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(row_theme.bg)
                            .hover(|style| style.opacity(0.9))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if this.playing_video_url.as_deref() == Some(play_url.as_str()) {
                                    this.stop_video_pip(cx);
                                } else {
                                    this.play_video_pip(
                                        play_url.clone(),
                                        Some(play_title.clone()),
                                        provider,
                                        cx,
                                    );
                                }
                            }))
                            .child(if playing { "■" } else { "▶" }),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(row_theme.fg_bright)
                                    .text_ellipsis()
                                    .child(clip_title),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(row_theme.fg_muted)
                                    .text_ellipsis()
                                    .child(format!(
                                        "{} · {}",
                                        clip.context,
                                        provider.label()
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .id(("research-clip-browser", index))
                            .cursor_pointer()
                            .flex_shrink_0()
                            .px_2()
                            .py_1()
                            .rounded(row_theme.small_radius())
                            .text_xs()
                            .text_color(row_theme.fg_muted)
                            .hover(|style| style.text_color(row_theme.fg_bright))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.open_article_in_browser(&browser_url, cx);
                            }))
                            .child("Browser"),
                    ),
            );
        }
        let zine_quotes = zine_quotes(&records);
        let zine_title = projects
            .iter()
            .find(|project| Some(project.id) == selected_project)
            .map(|project| project.title.clone());
        let zine = zine_title.map(|title| {
            build_zine_spread(&title, &summary, &subjects, &edges, &zine_quotes)
        });
        let zine_view = zine
            .as_ref()
            .filter(|spread| zine_has_spread(spread))
            .map(|spread| render_research_zine(spread, &theme, zine_cols, split_overview));

        let header_theme = theme.clone();
        let project_title = projects
            .iter()
            .find(|project| Some(project.id) == selected_project)
            .map(|project| project.title.clone());
        let subtitle = if reading {
            "Reading this post…".to_string()
        } else if researching_web {
            "Researching on the web…".to_string()
        } else if busy {
            self.status_message
                .clone()
                .unwrap_or_else(|| "Working…".into())
        } else if let Some(title) = project_title {
            title
        } else {
            "Read a post into topics, related stories, and a summary.".into()
        };
        let summary_section = div()
            .flex_1()
            .min_w(px(0.0))
            .p_5()
            .rounded(theme.radius())
            .bg(theme.bg_dark)
            .border_1()
            .border_color(theme.border_subtle)
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(theme.accent)
                            .child("LIVING SUMMARY"),
                    )
                    .when(selected_project.is_some(), |row| {
                        row.child(
                            div()
                                .text_xs()
                                .text_color(theme.fg_subtle)
                                .child(format!(
                                    "{} topics · {} links · {} clips",
                                    subjects.len(),
                                    edges.len(),
                                    clips.len()
                                )),
                        )
                    }),
            )
            .child(summary_body);

        let has_companion = !clips.is_empty() || selected_project.is_some();
        let companion_col = {
            let mut col = div()
                .flex()
                .flex_col()
                .gap_4()
                .when(split_overview, |el| el.w(px(companion_width)).flex_shrink_0())
                .when(!split_overview, |el| el.w_full());

            if !clips.is_empty() {
                col = col.child(
                    div()
                        .w_full()
                        .p_4()
                        .rounded(theme.radius())
                        .bg(theme.bg_dark)
                        .border_1()
                        .border_color(theme.border_subtle)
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
                                        .text_xs()
                                        .font_weight(gpui::FontWeight::BOLD)
                                        .text_color(theme.accent)
                                        .child(format!("WATCH · {}", clips.len())),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(theme.fg_subtle)
                                        .child("PiP via mpv"),
                                ),
                        )
                        .child(watch_col),
                );
            }

            if selected_project.is_some() {
                col = col.child(
                    div()
                        .w_full()
                        .p_4()
                        .rounded(theme.radius())
                        .bg(theme.bg_dark)
                        .border_1()
                        .border_color(theme.border_subtle)
                        .flex()
                        .flex_col()
                        .gap_3()
                        .child(
                            div()
                                .text_xs()
                                .font_weight(gpui::FontWeight::BOLD)
                                .text_color(theme.fg_subtle)
                                .child("ADD A TOPIC"),
                        )
                        .child(self.research_subject_input.clone())
                        .child(div().w_full().h(px(1.0)).bg(theme.border_subtle))
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .child(action_button(
                                    "research-save-links",
                                    "Save reference links",
                                    &theme,
                                    cx,
                                    |this, cx| {
                                        this.save_project_reference_links(cx);
                                    },
                                ))
                                .child(
                                    div()
                                        .id("research-delete-project")
                                        .cursor_pointer()
                                        .text_xs()
                                        .text_color(theme.red)
                                        .hover(|style| style.opacity(0.8))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.delete_selected_research_project(cx);
                                        }))
                                        .child("Delete project"),
                                ),
                        ),
                );
            }

            col
        };

        let top_band = if has_companion && split_overview {
            div()
                .w_full()
                .flex()
                .flex_row()
                .items_start()
                .gap_5()
                .child(summary_section)
                .child(companion_col)
        } else if has_companion {
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap_5()
                .child(summary_section)
                .child(companion_col)
        } else {
            div().w_full().child(summary_section)
        };

        let link_builder = div()
            .flex()
            .flex_col()
            .gap_3()
            .flex_1()
            .min_w(px(0.0))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(theme.fg_subtle)
                            .child("DRAW A LINK"),
                    )
                    .child(relation_row)
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_3()
                            .child(action_button(
                                "research-arm-link",
                                if armed {
                                    "Link armed"
                                } else {
                                    "Link selected topic"
                                },
                                &theme,
                                cx,
                                |this, cx| {
                                    if this.research_selected_subject_id.is_none() {
                                        this.error_message = Some("Select a topic first".into());
                                    } else {
                                        this.research_arm_link = !this.research_arm_link;
                                        this.error_message = None;
                                    }
                                    cx.notify();
                                },
                            ))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.fg_muted)
                                    .child(if armed {
                                        "Click the other topic."
                                    } else {
                                        "Pick a relation, then two topics."
                                    }),
                            ),
                    ),
            )
            .when(!edges.is_empty(), |col| {
                col.child(div().w_full().h(px(1.0)).bg(theme.border_subtle))
                    .child(
                        div()
                            .text_xs()
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(theme.fg_subtle)
                            .child(format!("CONNECTIONS · {}", edges.len())),
                    )
                    .child(edge_col)
            });

        let map_section = (selected_project.is_some() && !nodes.is_empty()).then(|| {
            let map_body = if split_map {
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .items_start()
                    .gap_5()
                    .child(div().flex_shrink_0().child(graph))
                    .child(link_builder)
            } else {
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(div().flex().justify_center().child(graph))
                    .child(link_builder)
            };

            div()
                .w_full()
                .p_5()
                .flex()
                .flex_col()
                .gap_4()
                .rounded(theme.radius())
                .bg(theme.bg_dark)
                .border_1()
                .border_color(theme.border_subtle)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .text_xs()
                                .font_weight(gpui::FontWeight::BOLD)
                                .text_color(theme.accent)
                                .child("TOPIC MAP & CONNECTIONS"),
                        )
                        .child(div().flex_1().h(px(1.0)).bg(theme.border_subtle)),
                )
                .child(map_body)
        });

        let inv_busy = self.investigation_busy;
        let active_lens = self.research_lens;
        let case_header = self.render_investigation_case_header(cx);
        let lens_bar = self.render_investigation_lens_bar(cx);
        let lens_content: gpui::AnyElement = match active_lens {
            ResearchLens::Claims => self.render_claims_lens(cx).into_any_element(),
            ResearchLens::WhoAndWhy => self
                .render_who_and_why_lens(split_map, cx)
                .into_any_element(),
            ResearchLens::StressTest => self
                .render_stress_test_lens(split_map)
                .into_any_element(),
            ResearchLens::WhereToLook => self
                .render_where_to_look_lens(split_map, cx)
                .into_any_element(),
            ResearchLens::Workspace => div()
                .w_full()
                .flex()
                .flex_col()
                .gap_6()
                .child(top_band)
                .when_some(zine_view, |parent, zine| parent.child(zine))
                .when(!subjects.is_empty(), |parent| {
                    parent.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_weight(gpui::FontWeight::BOLD)
                                            .text_color(theme.fg_subtle)
                                            .child(format!("TOPICS · {}", subjects.len())),
                                    )
                                    .child(div().flex_1().h(px(1.0)).bg(theme.border_subtle)),
                            )
                            .child(topic_grid),
                    )
                })
                .when_some(map_section, |parent, section| parent.child(section))
                .when_some(draft, |parent, draft| {
                    parent.child(
                        div()
                            .w_full()
                            .p_5()
                            .rounded(theme.radius())
                            .bg(theme.bg_dark)
                            .border_1()
                            .border_color(theme.border_subtle)
                            .flex()
                            .flex_col()
                            .gap_3()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_weight(gpui::FontWeight::BOLD)
                                            .text_color(theme.accent)
                                            .child(format!("LONGER NOTE · {}", draft.agent_name)),
                                    )
                                    .child(div().flex_1().h(px(1.0)).bg(theme.border_subtle)),
                            )
                            .child(
                                div()
                                    .max_w(px(880.0))
                                    .text_sm()
                                    .line_height(px(23.0))
                                    .text_color(theme.fg)
                                    .whitespace_normal()
                                    .child(draft.body),
                            ),
                    )
                })
                .into_any_element(),
        };

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.0))
            .h_full()
            .bg(theme.canvas_bg())
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .px_5()
                    .py_3()
                    .bg(theme.chrome_bg())
                    .border_b_1()
                    .border_color(theme.border_subtle)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2p5()
                            .min_w(px(0.0))
                            .flex_1()
                            .child(research_mark(&theme, inv_busy || reading || researching_web))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .min_w(px(0.0))
                                    .gap_0p5()
                                    .child(
                                        div()
                                            .text_base()
                                            .font_weight(gpui::FontWeight::BOLD)
                                            .text_color(theme.fg_bright)
                                            .child("Investigation Desk"),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(theme.fg_muted)
                                            .text_ellipsis()
                                            .child(subtitle),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .child(primary_button(
                                "research-investigate-post",
                                if inv_busy {
                                    "Investigating…"
                                } else {
                                    "✦ Investigate Post"
                                },
                                inv_busy,
                                inv_busy,
                                &header_theme,
                                cx,
                                |this, cx| this.run_post_investigation(cx),
                            ))
                            .child(action_button(
                                "research-add-article",
                                if reading {
                                    "Mapping…"
                                } else if busy {
                                    "Working…"
                                } else {
                                    "Topics & Map"
                                },
                                &header_theme,
                                cx,
                                |this, cx| {
                                    this.research_lens = ResearchLens::Workspace;
                                    this.import_saved_article_subjects(cx);
                                },
                            ))
                            .child(action_button(
                                "research-draft",
                                if busy { "Working…" } else { "Longer note" },
                                &header_theme,
                                cx,
                                |this, cx| {
                                    this.research_lens = ResearchLens::Workspace;
                                    this.draft_research_project(cx);
                                },
                            ))
                            .child(action_button(
                                "research-svg",
                                "Export zine",
                                &header_theme,
                                cx,
                                |this, cx| this.export_research_infographic(cx),
                            ))
                            .when(self.selected_research_project_id.is_some(), |el| {
                                let del_theme = header_theme.clone();
                                el.child(
                                    div()
                                        .id("research-header-delete")
                                        .cursor_pointer()
                                        .px_2p5()
                                        .py_1p5()
                                        .rounded(del_theme.small_radius())
                                        .bg(del_theme.bg_elevated)
                                        .border_1()
                                        .border_color(del_theme.red.opacity(0.35))
                                        .text_xs()
                                        .text_color(del_theme.red)
                                        .hover(|s| s.bg(del_theme.red.opacity(0.14)))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.delete_selected_research_project(cx);
                                        }))
                                        .child("Delete Case"),
                                )
                            }),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w(px(0.0))
                    .overflow_hidden()
                    .child(
                        div()
                            .w(px(layout.research_projects_width))
                            .flex_shrink_0()
                            .h_full()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .px_3()
                            .py_4()
                            .border_r_1()
                            .border_color(theme.border_subtle)
                            .bg(theme.chrome_bg())
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(theme.fg_subtle)
                                    .child("CASE FILES"),
                            )
                            .child(self.research_title_input.clone())
                            .child(
                                div()
                                    .id("research-scroll-projects")
                                    .flex_1()
                                    .overflow_y_scroll()
                                    .track_scroll(&self.research_scroll)
                                    .child(project_col),
                            ),
                    )
                    .child(
                        div()
                            .id("research-canvas-scroll")
                            .flex_1()
                            .min_w(px(0.0))
                            .h_full()
                            .overflow_y_scroll()
                            .px(px(layout.research_pad_x))
                            .py_6()
                            .flex()
                            .flex_col()
                            .items_center()
                            .child(
                                div()
                                    .w_full()
                                    .max_w(px(layout.research_max_width))
                                    .flex()
                                    .flex_col()
                                    .gap_5()
                                    .child(case_header)
                                    .child(lens_bar)
                                    .child(lens_content),
                            ),
                    ),
            )
    }
}

fn zine_quotes(records: &[research::ResearchRecord]) -> Vec<(String, String)> {
    let mut quotes = Vec::new();
    for record in records.iter().filter(|record| {
        record.origin == ORIGIN_WEB && !is_stored_link_quote(&record.quote)
    }) {
        if record.quote.trim().is_empty() {
            continue;
        }
        quotes.push((record.source_title.clone(), record.quote.clone()));
        if quotes.len() == 6 {
            return quotes;
        }
    }
    for record in records.iter().filter(|record| {
        record.origin != ORIGIN_WEB && !is_stored_link_quote(&record.quote)
    }) {
        if record.quote.trim().is_empty() {
            continue;
        }
        quotes.push((record.source_title.clone(), record.quote.clone()));
        if quotes.len() == 6 {
            break;
        }
    }
    quotes
}

fn render_research_zine(
    spread: &research::ZineSpread,
    theme: &OmarchyTheme,
    topic_cols: usize,
    wide_spread: bool,
) -> impl IntoElement {
    let mut topic_cards: Vec<gpui::AnyElement> = Vec::with_capacity(spread.topics.len());
    for topic in &spread.topics {
        let color = kind_color(&topic.kind, theme);
        let mut card = div()
            .w_full()
            .h_full()
            .p_3()
            .flex()
            .flex_col()
            .gap_1()
            .rounded(theme.small_radius())
            .bg(color.opacity(0.16))
            .border_1()
            .border_color(color)
            .child(
                div()
                    .text_xs()
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_color(color)
                    .child(topic.kind.to_uppercase()),
            )
            .child(
                div()
                    .text_sm()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(theme.fg_bright)
                    .whitespace_normal()
                    .child(topic.name.clone()),
            );
        if !topic.blurb.is_empty() {
            card = card.child(
                div()
                    .text_xs()
                    .text_color(theme.fg_muted)
                    .whitespace_normal()
                    .child(topic.blurb.clone()),
            );
        }
        topic_cards.push(card.into_any_element());
    }
    let topics = balanced_grid(topic_cards, topic_cols, 10.0);

    let mut links = div().flex().flex_col().gap_2();
    for link in &spread.links {
        let mut row = div().flex().flex_col().gap_0p5().child(
            div()
                .text_sm()
                .text_color(theme.fg_bright)
                .whitespace_normal()
                .child(format!(
                    "{}   {}   {}",
                    link.from, link.relation, link.to
                )),
        );
        if !link.note.is_empty() {
            row = row.child(
                div()
                    .text_xs()
                    .text_color(theme.fg_muted)
                    .whitespace_normal()
                    .child(link.note.clone()),
            );
        }
        links = links.child(row);
    }

    let quote = spread.quote.clone();
    let credit = spread.credit.clone();
    let dek = spread.dek.clone();
    let has_quote = !quote.is_empty();
    let has_links = !spread.links.is_empty();

    let quote_box = has_quote.then(|| {
        div()
            .p_3()
            .bg(theme.bg)
            .border_l_4()
            .border_color(theme.accent)
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .text_sm()
                    .line_height(px(22.0))
                    .text_color(theme.fg_bright)
                    .whitespace_normal()
                    .child(quote),
            )
            .when(!credit.is_empty(), |col| {
                col.child(
                    div()
                        .text_xs()
                        .text_color(theme.fg_muted)
                        .child(format!("— {credit}")),
                )
            })
    });

    let footer_band = match (quote_box, has_links) {
        (Some(qb), true) if wide_spread => Some(
            div()
                .w_full()
                .flex()
                .flex_row()
                .items_start()
                .gap_5()
                .child(div().flex_1().min_w(px(0.0)).child(qb))
                .child(div().flex_1().min_w(px(0.0)).child(links))
                .into_any_element(),
        ),
        (Some(qb), true) => Some(
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap_4()
                .child(qb)
                .child(links)
                .into_any_element(),
        ),
        (Some(qb), false) => Some(qb.into_any_element()),
        (None, true) => Some(links.into_any_element()),
        (None, false) => None,
    };

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap_4()
        .p_5()
        .rounded(theme.radius())
        .bg(theme.bg_dark)
        .border_1()
        .border_color(theme.border_subtle)
        .child(div().h(px(4.0)).w_full().bg(theme.accent))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_xs()
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(theme.accent)
                        .child("ZINE"),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.fg_subtle)
                        .child("FIELD NOTES"),
                ),
        )
        .child(
            div()
                .text_xl()
                .font_weight(gpui::FontWeight::BOLD)
                .text_color(theme.fg_bright)
                .whitespace_normal()
                .child(spread.title.clone()),
        )
        .when(!dek.is_empty(), |parent| {
            parent.child(
                div()
                    .text_sm()
                    .line_height(px(22.0))
                    .text_color(theme.fg_muted)
                    .whitespace_normal()
                    .child(dek),
            )
        })
        .when(!spread.topics.is_empty(), |parent| parent.child(topics))
        .when_some(footer_band, |parent, band| parent.child(band))
        .child(div().h(px(3.0)).w_full().bg(theme.fg_subtle))
}

fn research_mark(theme: &OmarchyTheme, pulse: bool) -> gpui::AnyElement {
    let mark = div()
        .flex()
        .items_center()
        .justify_center()
        .w(px(28.0))
        .h(px(28.0))
        .flex_shrink_0()
        .rounded(theme.small_radius())
        .bg(theme.accent_soft)
        .text_sm()
        .font_weight(gpui::FontWeight::BOLD)
        .text_color(theme.accent)
        .child("✶");
    if pulse {
        mark.with_animation(
            "research-reading-mark",
            Animation::new(Duration::from_millis(1100))
                .repeat()
                .with_easing(|t| (t * std::f32::consts::PI).sin()),
            |mark, delta| mark.opacity(0.35 + 0.65 * delta),
        )
        .into_any_element()
    } else {
        mark.into_any_element()
    }
}

/// Five bars that brighten in sequence while a research step is running.
fn research_activity_meter(color: gpui::Hsla, radius: gpui::Pixels) -> impl IntoElement {
    let mut row = div().flex().items_center().gap_1();
    for index in 0..5usize {
        row = row.child(
            div()
                .w(px(22.0))
                .h(px(4.0))
                .rounded(radius)
                .bg(color)
                .with_animation(
                    ("research-activity-bar", index),
                    Animation::new(Duration::from_millis(1200)).repeat().with_easing(
                        move |t| {
                            let phase = (t + index as f32 * 0.16) % 1.0;
                            (phase * std::f32::consts::PI).sin()
                        },
                    ),
                    |bar, delta| bar.opacity(0.18 + 0.82 * delta),
                ),
        );
    }
    row
}

fn action_button(
    id: &'static str,
    label: &'static str,
    theme: &OmarchyTheme,
    cx: &mut Context<OmafeedsApp>,
    action: impl Fn(&mut OmafeedsApp, &mut Context<OmafeedsApp>) + 'static,
) -> impl IntoElement {
    let theme = theme.clone();
    div()
        .id(id)
        .cursor_pointer()
        .px_2()
        .py_1()
        .rounded(theme.small_radius())
        .bg(theme.bg_elevated)
        .border_1()
        .border_color(theme.border_subtle)
        .text_xs()
        .text_color(theme.fg)
        .hover(|style| style.bg(theme.surface_hover).text_color(theme.fg_bright))
        .on_click(cx.listener(move |this, _, _, cx| action(this, cx)))
        .child(label)
}

fn primary_button(
    id: &'static str,
    label: &'static str,
    busy: bool,
    pulse: bool,
    theme: &OmarchyTheme,
    cx: &mut Context<OmafeedsApp>,
    action: impl Fn(&mut OmafeedsApp, &mut Context<OmafeedsApp>) + 'static,
) -> gpui::AnyElement {
    let theme = theme.clone();
    let button = div()
        .id(id)
        .cursor_pointer()
        .px_3()
        .py_1()
        .rounded(theme.small_radius())
        .bg(if busy {
            theme.accent_soft
        } else {
            theme.accent
        })
        .text_xs()
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(if busy { theme.accent } else { theme.accent_fg })
        .hover(|style| style.opacity(0.9))
        .on_click(cx.listener(move |this, _, _, cx| action(this, cx)))
        .child(label);
    if pulse {
        button
            .with_animation(
                "research-reading-button",
                Animation::new(Duration::from_millis(1100))
                    .repeat()
                    .with_easing(|t| (t * std::f32::consts::PI).sin()),
                |button, delta| button.opacity(0.55 + 0.45 * delta),
            )
            .into_any_element()
    } else {
        button.into_any_element()
    }
}
