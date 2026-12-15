use anyhow::anyhow;
use gpui::{Context, Window, div, prelude::*, px};

use crate::agent::run_research_prompt;
use crate::models::NavTarget;
use crate::research::{
    self, GRAPH_H, GRAPH_W, RELATIONS, edge_samples, infographic_svg, is_stored_link_quote,
    layout_nodes, research_draft_prompt, research_node_width, write_infographic,
};
use crate::theme::OmarchyTheme;
use crate::ui::app::OmafeedsApp;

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
                        self.research_subjects = view.subjects;
                        self.research_edges = view.edges;
                        self.research_records = view.records;
                        self.research_draft = view.draft;
                    }
                    Err(err) => self.error_message = Some(err.to_string()),
                }
            } else {
                self.selected_research_project_id = None;
                self.research_subjects.clear();
                self.research_edges.clear();
                self.research_records.clear();
                self.research_draft = None;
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
        cx.notify();
    }

    pub fn open_research_project(&mut self, project_id: i64, cx: &mut Context<Self>) {
        self.selected_research_project_id = Some(project_id);
        self.research_selected_subject_id = None;
        self.research_arm_link = false;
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
            norm,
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
            }
            Err(err) => self.error_message = Some(err.to_string()),
        }
        self.reload_research_projects(cx);
    }

    pub fn send_article_to_research(&mut self, article_id: i64, cx: &mut Context<Self>) {
        self.research_source_article_id = Some(article_id);
        let project_id = if let Some(project_id) = self.selected_research_project_id {
            project_id
        } else {
            let Ok(db) = self.storage.lock() else {
                self.error_message = Some("Database lock failed".into());
                cx.notify();
                return;
            };
            let title = db
                .get_article_by_id(article_id)
                .ok()
                .flatten()
                .map(|article| article.title)
                .unwrap_or_else(|| "Research".into());
            match db.create_research_project(&title) {
                Ok(project_id) => project_id,
                Err(err) => {
                    self.error_message = Some(err.to_string());
                    cx.notify();
                    return;
                }
            }
        };
        self.selected_research_project_id = Some(project_id);
        self.select_nav(NavTarget::Research, cx);
        self.import_article_subjects(project_id, article_id, cx);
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
        self.import_article_subjects(project_id, article_id, cx);
    }

    fn import_article_subjects(
        &mut self,
        project_id: i64,
        article_id: i64,
        cx: &mut Context<Self>,
    ) {
        let imported = self
            .storage
            .lock()
            .map_err(|_| anyhow!("database lock poisoned"))
            .and_then(|db| db.import_article_subjects(project_id, article_id));
        match imported {
            Ok(count) => {
                self.status_message = Some(format!(
                    "Placed {count} new subjects from the article into this project"
                ));
                self.error_message = None;
            }
            Err(err) => self.error_message = Some(err.to_string()),
        }
        self.reload_research_projects(cx);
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
                    self.status_message = Some(format!("Linked subjects with \"{relation}\""));
                    self.error_message = None;
                    self.research_arm_link = false;
                }
                Err(err) => self.error_message = Some(err.to_string()),
            }
            self.reload_research_projects(cx);
            return;
        }
        self.research_selected_subject_id = Some(subject_id);
        cx.notify();
    }

    pub fn delete_research_edge(&mut self, edge_id: i64, cx: &mut Context<Self>) {
        if let Ok(db) = self.storage.lock() {
            let _ = db.delete_project_edge(edge_id);
        }
        self.reload_research_projects(cx);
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
        let nodes = layout_nodes(&self.research_subjects);
        let mut quotes: Vec<(String, String)> = self
            .research_records
            .iter()
            .filter(|record| !is_stored_link_quote(&record.quote))
            .take(6)
            .map(|record| (record.source_title.clone(), record.quote.clone()))
            .collect();
        if quotes.is_empty() {
            quotes = self
                .research_records
                .iter()
                .take(6)
                .map(|record| (record.source_title.clone(), record.quote.clone()))
                .collect();
        }
        let svg = infographic_svg(&title, &nodes, &self.research_edges, &quotes);
        match write_infographic(project_id, &svg) {
            Ok(path) => {
                self.status_message = Some(format!("Wrote {}", path.display()));
                self.error_message = None;
            }
            Err(err) => self.error_message = Some(err.to_string()),
        }
        cx.notify();
    }

    pub fn render_research_view(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = self.theme.clone();
        let projects = self.research_projects.clone();
        let selected_project = self.selected_research_project_id;
        let nodes = layout_nodes(&self.research_subjects);
        let edges = self.research_edges.clone();
        let records = self.research_records.clone();
        let selected_subject = self.research_selected_subject_id;
        let relation = self.research_relation.clone();
        let armed = self.research_arm_link;
        let busy = self.research_busy;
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
            .h(px(GRAPH_H))
            .bg(theme.bg_darker)
            .rounded(theme.small_radius())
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
            edge_col = edge_col.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .text_xs()
                    .text_color(edge_theme.fg_muted)
                    .child(format!(
                        "{} — {} — {}",
                        edge.from_display, edge.relation, edge.to_display
                    ))
                    .child(
                        div()
                            .id(("research-edge-delete", edge_id as usize))
                            .cursor_pointer()
                            .text_color(edge_theme.fg_subtle)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.delete_research_edge(edge_id, cx);
                            }))
                            .child("remove"),
                    ),
            );
        }

        let selected_records: Vec<_> = records
            .iter()
            .filter(|record| Some(record.subject_id) == selected_subject)
            .cloned()
            .collect();
        let mut record_col = div().flex().flex_col().gap_2();
        for record in selected_records.iter().take(8) {
            let url = record.source_url.clone();
            let record_theme = theme.clone();
            record_col = record_col.child(
                div()
                    .id(("research-record", record.id as usize))
                    .cursor_pointer()
                    .p_2()
                    .rounded(record_theme.small_radius())
                    .bg(record_theme.bg_elevated)
                    .border_1()
                    .border_color(record_theme.border_subtle)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.open_article_in_browser(&url, cx);
                    }))
                    .child(
                        div()
                            .text_xs()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(record_theme.accent)
                            .child(format!("{} · {}", record.origin, record.source_title)),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(record_theme.fg)
                            .whitespace_normal()
                            .child(record.quote.clone()),
                    ),
            );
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

        let header_theme = theme.clone();
        div()
            .flex()
            .flex_col()
            .flex_1()
            .h_full()
            .bg(theme.bg)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .px_4()
                    .py_3()
                    .bg(theme.bg_dark)
                    .border_b_1()
                    .border_color(theme.border_subtle)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_base()
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(theme.fg_bright)
                                    .child("Research"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.fg_muted)
                                    .child("Subjects, the links you draw, stored sources, and a draft"),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .child(action_button(
                                "research-add-article",
                                "Add open article",
                                &header_theme,
                                cx,
                                |this, cx| this.import_saved_article_subjects(cx),
                            ))
                            .child(action_button(
                                "research-save-links",
                                "Save reference links",
                                &header_theme,
                                cx,
                                |this, cx| this.save_project_reference_links(cx),
                            ))
                            .child(action_button(
                                "research-wiki",
                                if busy { "Working…" } else { "Wikipedia" },
                                &header_theme,
                                cx,
                                |this, cx| this.fetch_selected_wikipedia(cx),
                            ))
                            .child(action_button(
                                "research-draft",
                                if busy { "Drafting…" } else { "Draft with Grok" },
                                &header_theme,
                                cx,
                                |this, cx| this.draft_research_project(cx),
                            ))
                            .child(action_button(
                                "research-svg",
                                "Export infographic",
                                &header_theme,
                                cx,
                                |this, cx| this.export_research_infographic(cx),
                            )),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_1()
                    .overflow_hidden()
                    .child(
                        div()
                            .w(px(240.0))
                            .h_full()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .px_3()
                            .py_3()
                            .border_r_1()
                            .border_color(theme.border_subtle)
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
                            .h_full()
                            .overflow_y_scroll()
                            .px_4()
                            .py_4()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(self.research_subject_input.clone())
                                    .child(relation_row),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.fg_muted)
                                    .child(if armed {
                                        "Click another subject to draw the link."
                                    } else {
                                        "Pick a relation, arm a link, then click the other subject."
                                    }),
                            )
                            .child(action_button(
                                "research-arm-link",
                                if armed { "Link armed" } else { "Link selected subject" },
                                &theme,
                                cx,
                                |this, cx| {
                                    if this.research_selected_subject_id.is_none() {
                                        this.error_message = Some("Select a subject first".into());
                                    } else {
                                        this.research_arm_link = !this.research_arm_link;
                                        this.error_message = None;
                                    }
                                    cx.notify();
                                },
                            ))
                            .child(if nodes.is_empty() {
                                div()
                                    .text_sm()
                                    .text_color(theme.fg_muted)
                                    .child("Add a subject, or send an article here from the reader. The graph draws the subjects you keep.")
                                    .into_any_element()
                            } else {
                                graph.into_any_element()
                            })
                            .child(edge_col)
                            .when(selected_project.is_some(), |parent| {
                                parent.child(
                                    div()
                                        .id("research-delete-project")
                                        .cursor_pointer()
                                        .text_xs()
                                        .text_color(theme.red)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.delete_selected_research_project(cx);
                                        }))
                                        .child("Delete project"),
                                )
                            }),
                    )
                    .child(
                        div()
                            .id("research-detail-scroll")
                            .w(px(320.0))
                            .h_full()
                            .overflow_y_scroll()
                            .px_3()
                            .py_3()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .border_l_1()
                            .border_color(theme.border_subtle)
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(theme.fg_subtle)
                                    .child("STORED RESEARCH"),
                            )
                            .child(record_col)
                            .when_some(draft, |parent, draft| {
                                parent.child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap_1()
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                .text_color(theme.fg_subtle)
                                                .child(format!("DRAFT · {}", draft.agent_name)),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(theme.fg)
                                                .whitespace_normal()
                                                .child(draft.body),
                                        ),
                                )
                            }),
                    ),
            )
    }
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
