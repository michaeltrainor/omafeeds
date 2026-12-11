use gpui::{Context, Focusable, FontWeight, Window, div, prelude::*, px};

use crate::dossiers::{
    default_dossier_export_dir, render_dossier_markdown, run_dossier_synthesis,
    write_dossier_markdown,
};
use crate::models::NavTarget;
use crate::ui::app::OmafeedsApp;

impl OmafeedsApp {
    pub fn reload_dossiers(&mut self, cx: &mut Context<Self>) {
        let previous = self.selected_dossier_id;
        if let Ok(db) = self.storage.lock() {
            self.dossiers = db.list_dossiers().unwrap_or_default();
            self.pinned_article_ids = db.pinned_article_ids().unwrap_or_default();
            if self
                .selected_dossier_id
                .is_some_and(|id| !self.dossiers.iter().any(|d| d.id == id))
            {
                self.selected_dossier_id = None;
            }
            if self.selected_dossier_id.is_none() {
                self.selected_dossier_id = self.dossiers.first().map(|d| d.id);
            }
            self.dossier_pins = self
                .selected_dossier_id
                .and_then(|id| db.list_pins(id).ok())
                .unwrap_or_default();
        }
        if self.selected_dossier_id != previous {
            self.editing_pin_id = None;
            self.sync_dossier_inputs(cx);
        } else if self
            .editing_pin_id
            .is_some_and(|id| !self.dossier_pins.iter().any(|pin| pin.article_id == id))
        {
            self.editing_pin_id = None;
            self.dossier_annotation_input
                .update(cx, |input, cx| input.set_text(String::new(), cx));
        }
        cx.notify();
    }

    pub fn sync_dossier_inputs(&mut self, cx: &mut Context<Self>) {
        let (name, notes) = self
            .dossiers
            .iter()
            .find(|d| Some(d.id) == self.selected_dossier_id)
            .map(|d| (d.name.clone(), d.notes.clone()))
            .unwrap_or_default();
        self.dossier_name_input
            .update(cx, |input, cx| input.set_text(name, cx));
        self.dossier_notes_input
            .update(cx, |input, cx| input.set_text(notes, cx));
        self.dossier_annotation_input
            .update(cx, |input, cx| input.set_text(String::new(), cx));
        self.editing_pin_id = None;
    }

    pub fn select_dossier(&mut self, id: i64, cx: &mut Context<Self>) {
        if self.selected_dossier_id == Some(id) {
            return;
        }
        self.selected_dossier_id = Some(id);
        self.editing_pin_id = None;
        if let Ok(db) = self.storage.lock() {
            self.dossier_pins = db.list_pins(id).unwrap_or_default();
        }
        self.sync_dossier_inputs(cx);
        cx.notify();
    }

    pub fn save_dossier_notes(&mut self, notes: &str, cx: &mut Context<Self>) {
        let Some(id) = self.selected_dossier_id else {
            return;
        };
        if self
            .dossiers
            .iter()
            .find(|d| d.id == id)
            .is_some_and(|d| d.notes == notes)
        {
            return;
        }
        let saved = self
            .storage
            .lock()
            .ok()
            .and_then(|db| db.set_dossier_notes(id, notes).ok())
            .is_some();
        if !saved {
            return;
        }
        if let Some(dossier) = self.dossiers.iter_mut().find(|d| d.id == id) {
            dossier.notes = notes.to_string();
        }
        cx.notify();
    }

    pub fn rename_selected_dossier(&mut self, name: &str, cx: &mut Context<Self>) {
        let Some(id) = self.selected_dossier_id else {
            return;
        };
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return;
        }
        let saved = self
            .storage
            .lock()
            .ok()
            .and_then(|db| db.rename_dossier(id, trimmed).ok())
            .is_some();
        if !saved {
            self.error_message = Some("Could not rename dossier".into());
            cx.notify();
            return;
        }
        if let Some(dossier) = self.dossiers.iter_mut().find(|d| d.id == id) {
            dossier.name = trimmed.to_string();
        }
        self.status_message = Some(format!("Renamed dossier to \"{trimmed}\""));
        self.error_message = None;
        cx.notify();
    }

    pub fn save_pin_annotation(&mut self, annotation: &str, cx: &mut Context<Self>) {
        let (Some(dossier_id), Some(article_id)) = (self.selected_dossier_id, self.editing_pin_id)
        else {
            return;
        };
        if self
            .dossier_pins
            .iter()
            .find(|pin| pin.article_id == article_id)
            .is_some_and(|pin| pin.annotation == annotation)
        {
            return;
        }
        let saved = self
            .storage
            .lock()
            .ok()
            .and_then(|db| {
                db.set_pin_annotation(dossier_id, article_id, annotation)
                    .ok()
            })
            .is_some();
        if !saved {
            return;
        }
        if let Some(pin) = self
            .dossier_pins
            .iter_mut()
            .find(|pin| pin.article_id == article_id)
        {
            pin.annotation = annotation.to_string();
        }
        cx.notify();
    }

    pub fn create_blank_dossier(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let created = match self.storage.lock() {
            Ok(db) => db.create_dossier("Untitled Dossier"),
            Err(_) => {
                self.error_message = Some("database lock error".into());
                cx.notify();
                return;
            }
        };
        match created {
            Ok(dossier) => {
                self.selected_dossier_id = None;
                self.reload_dossiers(cx);
                self.select_dossier(dossier.id, cx);
                self.status_message = Some("Created \"Untitled Dossier\"".into());
                self.error_message = None;
                let handle = self.dossier_name_input.read(cx).focus_handle(cx);
                handle.focus(window, cx);
            }
            Err(err) => {
                self.error_message = Some(format!("Could not create dossier: {err}"));
                cx.notify();
            }
        }
    }

    pub fn delete_selected_dossier(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.selected_dossier_id else {
            return;
        };
        let name = self
            .dossiers
            .iter()
            .find(|d| d.id == id)
            .map(|d| d.name.clone())
            .unwrap_or_else(|| "Dossier".into());
        let deleted = match self.storage.lock() {
            Ok(db) => db.delete_dossier(id),
            Err(_) => {
                self.error_message = Some("database lock error".into());
                cx.notify();
                return;
            }
        };
        match deleted {
            Ok(()) => {
                self.selected_dossier_id = None;
                self.reload_dossiers(cx);
                self.status_message = Some(format!("Deleted \"{name}\""));
                self.error_message = None;
            }
            Err(err) => {
                self.error_message = Some(format!("Could not delete dossier: {err}"));
                cx.notify();
            }
        }
    }

    pub fn begin_pin_to_dossier(&mut self, article_id: i64, cx: &mut Context<Self>) {
        self.context_menu = None;
        if let Ok(db) = self.storage.lock() {
            self.dossiers = db.list_dossiers().unwrap_or_default();
        }
        match self.dossiers.len() {
            0 => {
                let created = self
                    .storage
                    .lock()
                    .ok()
                    .and_then(|db| db.create_dossier("Research").ok());
                let Some(dossier) = created else {
                    self.error_message = Some("Could not create a dossier".into());
                    cx.notify();
                    return;
                };
                self.pin_article_to_dossier(dossier.id, article_id, cx);
            }
            1 => {
                let id = self.dossiers[0].id;
                self.pin_article_to_dossier(id, article_id, cx);
            }
            _ => {
                self.pin_picker_article_id = Some(article_id);
                cx.notify();
            }
        }
    }

    pub fn pin_article_to_dossier(
        &mut self,
        dossier_id: i64,
        article_id: i64,
        cx: &mut Context<Self>,
    ) {
        let name = self
            .dossiers
            .iter()
            .find(|d| d.id == dossier_id)
            .map(|d| d.name.clone())
            .or_else(|| {
                self.storage
                    .lock()
                    .ok()
                    .and_then(|db| db.get_dossier(dossier_id).ok().flatten())
                    .map(|dossier| dossier.name)
            })
            .unwrap_or_else(|| "Dossier".into());
        let result = match self.storage.lock() {
            Ok(db) => db
                .pin_article(dossier_id, article_id)
                .map_err(|err| err.to_string()),
            Err(_) => Err("database lock error".into()),
        };
        self.pin_picker_article_id = None;
        match result {
            Ok(inserted) => {
                self.reload_dossiers(cx);
                self.status_message = Some(if inserted {
                    format!("Pinned to \"{name}\"")
                } else {
                    format!("Already in \"{name}\"")
                });
                self.error_message = None;
            }
            Err(err) => {
                self.error_message = Some(format!("Could not pin article: {err}"));
                cx.notify();
            }
        }
    }

    pub fn pin_to_new_dossier(
        &mut self,
        article_id: i64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let created = match self.storage.lock() {
            Ok(db) => db
                .create_dossier("Untitled Dossier")
                .map_err(|err| err.to_string()),
            Err(_) => Err("database lock error".into()),
        };
        let dossier = match created {
            Ok(dossier) => dossier,
            Err(err) => {
                self.error_message = Some(format!("Could not create dossier: {err}"));
                cx.notify();
                return;
            }
        };
        let pinned = match self.storage.lock() {
            Ok(db) => db
                .pin_article(dossier.id, article_id)
                .map_err(|err| err.to_string()),
            Err(_) => Err("database lock error".into()),
        };
        self.pin_picker_article_id = None;
        self.selected_dossier_id = Some(dossier.id);
        match pinned {
            Ok(_) => {
                self.status_message = Some("Pinned to \"Untitled Dossier\"".into());
                self.error_message = None;
            }
            Err(err) => {
                self.error_message = Some(format!("Could not pin article: {err}"));
            }
        }
        self.select_nav(NavTarget::Dossiers, cx);
        self.sync_dossier_inputs(cx);
        let handle = self.dossier_name_input.read(cx).focus_handle(cx);
        handle.focus(window, cx);
    }

    pub fn unpin_selected(&mut self, article_id: i64, cx: &mut Context<Self>) {
        let Some(dossier_id) = self.selected_dossier_id else {
            return;
        };
        let removed = match self.storage.lock() {
            Ok(db) => db.unpin_article(dossier_id, article_id),
            Err(_) => {
                self.error_message = Some("database lock error".into());
                cx.notify();
                return;
            }
        };
        match removed {
            Ok(()) => {
                if self.editing_pin_id == Some(article_id) {
                    self.editing_pin_id = None;
                }
                self.reload_dossiers(cx);
                self.status_message = Some("Removed pin".into());
                self.error_message = None;
            }
            Err(err) => {
                self.error_message = Some(format!("Could not unpin article: {err}"));
                cx.notify();
            }
        }
    }

    pub fn edit_pin_annotation(
        &mut self,
        article_id: i64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let annotation = self
            .dossier_pins
            .iter()
            .find(|pin| pin.article_id == article_id)
            .map(|pin| pin.annotation.clone())
            .unwrap_or_default();
        self.editing_pin_id = Some(article_id);
        self.dossier_annotation_input
            .update(cx, |input, cx| input.set_text(annotation, cx));
        let handle = self.dossier_annotation_input.read(cx).focus_handle(cx);
        handle.focus(window, cx);
        cx.notify();
    }

    pub fn synthesize_selected_dossier(&mut self, cx: &mut Context<Self>) {
        if self.dossier_busy.is_some() || self.ai_busy.is_some() {
            return;
        }
        let Some(id) = self.selected_dossier_id else {
            self.error_message = Some("Create a dossier first".into());
            cx.notify();
            return;
        };
        let articles: Vec<_> = self
            .dossier_pins
            .iter()
            .filter_map(|pin| pin.article.clone())
            .collect();
        if articles.is_empty() {
            self.error_message = Some("Pin at least one article before synthesizing.".into());
            cx.notify();
            return;
        }
        let name = self
            .dossiers
            .iter()
            .find(|d| d.id == id)
            .map(|d| d.name.clone())
            .unwrap_or_else(|| "Dossier".into());
        let notes = self
            .dossiers
            .iter()
            .find(|d| d.id == id)
            .map(|d| d.notes.clone())
            .unwrap_or_default();
        let status_name = name.clone();
        let settings = self.settings.clone();
        let agent_label = self.active_agent_label();
        self.dossier_busy = Some(format!("Synthesizing \"{name}\" with {agent_label}…"));
        self.error_message = None;
        cx.notify();

        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { run_dossier_synthesis(&settings, &name, &notes, &articles) })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.dossier_busy = None;
                match result {
                    Ok((agent_id, memo)) => {
                        let saved = app
                            .storage
                            .lock()
                            .ok()
                            .and_then(|db| db.save_dossier_memo(id, &memo).ok())
                            .is_some();
                        if saved {
                            app.reload_dossiers(cx);
                            app.status_message =
                                Some(format!("Synthesized \"{status_name}\" with {agent_id}"));
                            app.error_message = None;
                        } else {
                            app.error_message = Some("Could not save dossier synthesis".into());
                        }
                    }
                    Err(err) => {
                        app.error_message = Some(format!("Dossier synthesis failed: {err}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn export_selected_dossier(&mut self, cx: &mut Context<Self>) {
        let Some(dossier) = self
            .dossiers
            .iter()
            .find(|d| Some(d.id) == self.selected_dossier_id)
            .cloned()
        else {
            self.error_message = Some("Create a dossier first".into());
            cx.notify();
            return;
        };
        let markdown = render_dossier_markdown(&dossier, &self.dossier_pins);
        let dir = default_dossier_export_dir();
        match write_dossier_markdown(&dir, &dossier, &markdown) {
            Ok(path) => {
                self.status_message = Some(format!("Exported Markdown to {}", path.display()));
                self.error_message = None;
            }
            Err(err) => {
                self.error_message = Some(format!("Markdown export failed: {err}"));
            }
        }
        cx.notify();
    }

    pub fn render_dossiers_view(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = self.theme.clone();
        let selected_id = self.selected_dossier_id;
        let mut list = div().flex().flex_col().gap_0p5().child(
            div()
                .id("dossier-new")
                .cursor_pointer()
                .px_2p5()
                .py_1p5()
                .mb_1()
                .rounded(t.small_radius())
                .bg(t.accent)
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(t.accent_fg)
                .hover(|s| s.opacity(0.9))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.create_blank_dossier(window, cx);
                }))
                .child("+ New dossier"),
        );
        if self.dossiers.is_empty() {
            list =
                list.child(
                    div().px_2().py_2().text_xs().text_color(t.fg_muted).child(
                        "No dossiers yet. Pin an article from the reader, or create one here.",
                    ),
                );
        }
        for dossier in &self.dossiers {
            let id = dossier.id;
            let active = selected_id == Some(id);
            let t_row = t.clone();
            list = list.child(
                div()
                    .id(gpui::SharedString::from(format!("dossier-row-{id}")))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .px_2p5()
                    .py_1p5()
                    .rounded(t_row.small_radius())
                    .bg(if active {
                        t_row.accent_soft
                    } else {
                        gpui::transparent_black()
                    })
                    .hover(|s| {
                        s.bg(if active {
                            t_row.accent_soft
                        } else {
                            t_row.surface_hover
                        })
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.select_dossier(id, cx);
                    }))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .text_sm()
                            .text_color(if active { t_row.fg_bright } else { t_row.fg })
                            .when(active, |el| el.font_weight(FontWeight::SEMIBOLD))
                            .truncate()
                            .child(dossier.name.clone()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(t_row.fg_muted)
                            .child(format!("{}", dossier.pin_count)),
                    ),
            );
        }

        let detail = if let Some(dossier) = self
            .dossiers
            .iter()
            .find(|d| Some(d.id) == selected_id)
            .cloned()
        {
            self.render_dossier_detail(&dossier, window, cx)
                .into_any_element()
        } else {
            div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_sm()
                .text_color(t.fg_muted)
                .child("Select or create a dossier.")
                .into_any_element()
        };

        div()
            .flex()
            .flex_row()
            .size_full()
            .min_h(px(0.0))
            .child(
                div()
                    .id("dossier-list-scroll")
                    .flex()
                    .flex_col()
                    .w(px(240.0))
                    .flex_shrink_0()
                    .h_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.dossier_list_scroll)
                    .bg(t.bg_dark)
                    .border_r_1()
                    .border_color(t.border_subtle)
                    .px_2p5()
                    .py_3()
                    .child(
                        div()
                            .px_1()
                            .pb_2()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.fg_subtle)
                            .child("DOSSIERS"),
                    )
                    .child(list),
            )
            .child(detail)
    }

    fn render_dossier_detail(
        &self,
        dossier: &crate::dossiers::Dossier,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = self.theme.clone();
        let busy = self.dossier_busy.clone();
        let mut body = div()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .id("dossier-synthesize")
                            .cursor_pointer()
                            .px_2p5()
                            .py_1()
                            .rounded(t.small_radius())
                            .bg(t.magenta.opacity(0.18))
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.magenta)
                            .hover(|s| s.opacity(0.85))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.synthesize_selected_dossier(cx);
                            }))
                            .child("✦ Synthesize Dossier"),
                    )
                    .child(
                        div()
                            .id("dossier-export")
                            .cursor_pointer()
                            .px_2p5()
                            .py_1()
                            .rounded(t.small_radius())
                            .bg(t.bg_elevated)
                            .border_1()
                            .border_color(t.border_subtle)
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.fg)
                            .hover(|s| s.bg(t.surface_hover).text_color(t.fg_bright))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.export_selected_dossier(cx);
                            }))
                            .child("Export Markdown"),
                    )
                    .child(
                        div()
                            .id("dossier-delete")
                            .cursor_pointer()
                            .px_2p5()
                            .py_1()
                            .rounded(t.small_radius())
                            .text_xs()
                            .text_color(t.red)
                            .hover(|s| s.bg(t.red.opacity(0.12)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.delete_selected_dossier(cx);
                            }))
                            .child("Delete"),
                    ),
            )
            .child(section_label(&t, "NAME"))
            .child(self.dossier_name_input.clone())
            .child(section_label(&t, "NOTES"))
            .child(self.dossier_notes_input.clone());

        if !dossier.notes.trim().is_empty() {
            let mut readout = div().flex().flex_col().gap_1();
            for (idx, paragraph) in dossier.notes.split('\n').enumerate() {
                if paragraph.trim().is_empty() {
                    continue;
                }
                readout = readout.child(
                    div()
                        .id(gpui::SharedString::from(format!("dossier-note-line-{idx}")))
                        .text_sm()
                        .text_color(t.fg)
                        .child(paragraph.to_string()),
                );
            }
            body = body.child(readout);
        }

        if let Some(msg) = &busy {
            body = body.child(
                div()
                    .px_3p5()
                    .py_2p5()
                    .rounded(t.small_radius())
                    .bg(t.magenta.opacity(0.14))
                    .border_1()
                    .border_color(t.magenta.opacity(0.4))
                    .text_xs()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.magenta)
                    .child(format!("✦ {msg}")),
            );
        }

        if let Some(memo) = &dossier.memo {
            let mut memo_card = div()
                .p_3p5()
                .rounded(t.small_radius())
                .bg(t.bg_elevated)
                .border_1()
                .border_color(t.border_subtle)
                .flex()
                .flex_col()
                .gap_2()
                .child(section_label(&t, "SYNTHESIS"))
                .child(div().text_xs().text_color(t.fg_muted).child(format!(
                    "{} · {}",
                    memo.agent_name,
                    memo.generated_at.format("%Y-%m-%d %H:%M UTC")
                )));
            if !memo.thesis.trim().is_empty() {
                memo_card = memo_card.child(
                    div()
                        .text_sm()
                        .text_color(t.fg_bright)
                        .child(memo.thesis.clone()),
                );
            }
            for (idx, finding) in memo.findings.iter().enumerate() {
                let cites = finding
                    .article_ids
                    .iter()
                    .filter_map(|id| self.dossier_pins.iter().find(|pin| pin.article_id == *id))
                    .filter_map(|pin| pin.article.as_ref())
                    .map(|article| {
                        if article.feed_title.trim().is_empty() {
                            article.title.clone()
                        } else {
                            article.feed_title.clone()
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                memo_card = memo_card.child(
                    div()
                        .id(gpui::SharedString::from(format!("dossier-finding-{idx}")))
                        .text_sm()
                        .text_color(t.fg)
                        .child(if cites.is_empty() {
                            finding.claim.clone()
                        } else {
                            format!("{} ({cites})", finding.claim)
                        }),
                );
            }
            for item in &memo.tensions {
                memo_card = memo_card.child(
                    div()
                        .text_xs()
                        .text_color(t.fg_muted)
                        .child(format!("Tension: {item}")),
                );
            }
            for item in &memo.open_questions {
                memo_card = memo_card.child(
                    div()
                        .text_xs()
                        .text_color(t.fg_muted)
                        .child(format!("Open: {item}")),
                );
            }
            body = body.child(memo_card);
        }

        body = body.child(section_label(&t, "PINNED ARTICLES"));
        if self.dossier_pins.is_empty() {
            body = body.child(
                div()
                    .text_xs()
                    .text_color(t.fg_muted)
                    .child("Pin articles from the reader toolbar or the right-click menu."),
            );
        }
        for pin in &self.dossier_pins {
            let article_id = pin.article_id;
            let title = pin
                .article
                .as_ref()
                .map(|article| article.title.clone())
                .unwrap_or_else(|| format!("Unavailable article {article_id}"));
            let meta = pin
                .article
                .as_ref()
                .map(|article| format!("{} · {}", article.feed_title, article.relative_time()))
                .unwrap_or_default();
            let active = self.editing_pin_id == Some(article_id);
            let t_pin = t.clone();
            let mut row = div()
                .id(gpui::SharedString::from(format!(
                    "dossier-pin-{article_id}"
                )))
                .p_3()
                .rounded(t_pin.small_radius())
                .bg(if active {
                    t_pin.accent_soft
                } else {
                    t_pin.bg_dark
                })
                .border_1()
                .border_color(if active {
                    t_pin.accent.opacity(0.4)
                } else {
                    t_pin.border_subtle
                })
                .flex()
                .flex_col()
                .gap_1()
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.edit_pin_annotation(article_id, window, cx);
                }))
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t_pin.fg_bright)
                        .child(title),
                )
                .child(div().text_xs().text_color(t_pin.fg_muted).child(meta))
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .child(
                            div()
                                .id(gpui::SharedString::from(format!(
                                    "dossier-pin-open-{article_id}"
                                )))
                                .cursor_pointer()
                                .px_2()
                                .py_0p5()
                                .rounded(t_pin.small_radius())
                                .bg(t_pin.bg_elevated)
                                .text_xs()
                                .text_color(t_pin.fg)
                                .hover(|s| s.bg(t_pin.surface_hover))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.open_article_in_reader(article_id, cx);
                                }))
                                .child("Open"),
                        )
                        .child(
                            div()
                                .id(gpui::SharedString::from(format!(
                                    "dossier-pin-unpin-{article_id}"
                                )))
                                .cursor_pointer()
                                .px_2()
                                .py_0p5()
                                .rounded(t_pin.small_radius())
                                .text_xs()
                                .text_color(t_pin.red)
                                .hover(|s| s.bg(t_pin.red.opacity(0.12)))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.unpin_selected(article_id, cx);
                                }))
                                .child("Unpin"),
                        ),
                );
            if !pin.annotation.trim().is_empty() && !active {
                row = row.child(
                    div()
                        .text_xs()
                        .text_color(t_pin.fg)
                        .child(format!("Note: {}", pin.annotation)),
                );
            }
            if active {
                row = row.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(section_label(&t_pin, "PIN NOTE"))
                        .child(self.dossier_annotation_input.clone()),
                );
            }
            body = body.child(row);
        }

        div()
            .id("dossier-detail-scroll")
            .flex_1()
            .h_full()
            .min_w(px(0.0))
            .overflow_y_scroll()
            .track_scroll(&self.dossier_detail_scroll)
            .px_6()
            .py_4()
            .flex()
            .flex_col()
            .child(
                div()
                    .w_full()
                    .max_w(px(760.0))
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(body),
            )
    }

    pub fn render_pin_picker(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = self.theme.clone();
        let Some(article_id) = self.pin_picker_article_id else {
            return div().into_any_element();
        };
        let mut rows = div().flex().flex_col().gap_1();
        for dossier in &self.dossiers {
            let id = dossier.id;
            let t_row = t.clone();
            rows = rows.child(
                div()
                    .id(gpui::SharedString::from(format!("pin-pick-{id}")))
                    .cursor_pointer()
                    .px_3()
                    .py_2()
                    .rounded(t_row.small_radius())
                    .bg(t_row.bg_elevated)
                    .hover(|s| s.bg(t_row.surface_hover))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.pin_article_to_dossier(id, article_id, cx);
                    }))
                    .child(
                        div()
                            .text_sm()
                            .text_color(t_row.fg_bright)
                            .child(dossier.name.clone()),
                    ),
            );
        }
        rows = rows.child(
            div()
                .id("pin-pick-new")
                .cursor_pointer()
                .px_3()
                .py_2()
                .rounded(t.small_radius())
                .bg(t.accent_soft)
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(t.accent)
                .hover(|s| s.opacity(0.88))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.pin_to_new_dossier(article_id, window, cx);
                }))
                .child("+ New dossier"),
        );

        div()
            .id("pin-picker-backdrop")
            .absolute()
            .inset_0()
            .bg(gpui::black().opacity(0.55))
            .flex()
            .items_center()
            .justify_center()
            .p_6()
            .on_click(cx.listener(|this, _, window, cx| {
                this.pin_picker_article_id = None;
                this.focus_handle.focus(window, cx);
                cx.notify();
            }))
            .child(
                div()
                    .id("pin-picker-panel")
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .w(px(360.0))
                    .max_h(px(480.0))
                    .p_4()
                    .rounded(t.radius())
                    .bg(t.bg)
                    .border_1()
                    .border_color(t.border)
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.fg_bright)
                            .child("Pin to Dossier"),
                    )
                    .child(rows),
            )
            .into_any_element()
    }
}

fn section_label(t: &crate::theme::OmarchyTheme, text: &str) -> gpui::Div {
    div()
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(t.fg_subtle.clone())
        .child(text.to_string())
}
