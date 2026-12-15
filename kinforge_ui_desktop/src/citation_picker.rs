//! Explicit, read-only citation selection. Never infer identity from a name.
use super::*;
use kinforge_core::{KinforgeError, KinforgeResult};
use std::collections::HashMap;

const PAGE: usize = 12;

struct Row {
    citation: Citation,
    event: Event,
    source_title: String,
    people: String,
    label: String,
    search: String,
}

pub(super) struct Picker {
    destination: Event,
    rows: Vec<Row>,
    query: String,
    filtered_query: Option<String>,
    matches: Vec<usize>,
    page: usize,
    error: String,
}

fn participant_label(event: &Event, people: &HashMap<PersonId, String>) -> KinforgeResult<String> {
    std::iter::once(&event.person_id)
        .chain(event.partner_id.iter())
        .chain(event.additional_parent_id.iter())
        .map(|id| {
            people.get(id).cloned().ok_or_else(|| {
                KinforgeError::Validation(format!("Unresolved citation participant {id}"))
            })
        })
        .collect::<KinforgeResult<Vec<_>>>()
        .map(|names| names.join(" / "))
}

impl Picker {
    pub(super) fn load(app: &Application, destination: &EventId) -> KinforgeResult<Self> {
        let db = app.database();
        db.atomic(|| {
            let destination = db.get_event(destination)?;
            let people: HashMap<_, _> = db
                .list_people()?
                .into_iter()
                .map(|p| {
                    let name = p.display_name();
                    (p.id, name)
                })
                .collect();
            let sources: HashMap<_, _> = db
                .list_sources()?
                .into_iter()
                .map(|s| (s.id, s.title))
                .collect();
            let events: HashMap<_, _> = db
                .list_all_events()?
                .into_iter()
                .map(|e| (e.id.clone(), e))
                .collect();
            let mut rows = Vec::new();
            for citation in db.list_all_citations()? {
                if citation.event_id == destination.id {
                    continue;
                }
                let event = events.get(&citation.event_id).ok_or_else(|| {
                    KinforgeError::Validation(format!(
                        "Unresolved citation event {}",
                        citation.event_id
                    ))
                })?;
                let source_title = sources.get(&citation.source_id).ok_or_else(|| {
                    KinforgeError::Validation(format!(
                        "Unresolved citation source {}",
                        citation.source_id
                    ))
                })?;
                let participants = participant_label(event, &people)?;
                let label = format!(
                    "{} | {} | {}",
                    participants,
                    event.event_type,
                    event
                        .date
                        .as_ref()
                        .map(ToString::to_string)
                        .unwrap_or_else(|| "Undated".into())
                );
                let search = format!(
                    "{} {} {} {} {}",
                    source_title,
                    label,
                    citation.page.as_deref().unwrap_or(""),
                    citation.notes.as_deref().unwrap_or(""),
                    citation.confidence
                )
                .to_lowercase();
                rows.push(Row {
                    citation,
                    event: event.clone(),
                    source_title: source_title.clone(),
                    people: participants,
                    label,
                    search,
                });
            }
            rows.sort_by(|a, b| {
                a.source_title
                    .to_lowercase()
                    .cmp(&b.source_title.to_lowercase())
                    .then_with(|| a.label.cmp(&b.label))
                    .then_with(|| a.citation.id.to_string().cmp(&b.citation.id.to_string()))
            });
            Ok(Self {
                destination,
                rows,
                query: String::new(),
                filtered_query: None,
                matches: Vec::new(),
                page: 0,
                error: String::new(),
            })
        })
    }

    fn filter(&mut self) {
        if self.filtered_query.as_deref() == Some(self.query.as_str()) {
            return;
        }
        let normalized = self.query.to_lowercase();
        let text = normalized.trim();
        let explicit_id = text.strip_prefix("id:");
        let exact_id = CitationId::from_str(explicit_id.unwrap_or(text).trim())
            .ok()
            .map(|id| id.as_str());
        let terms: Vec<_> = text.split_whitespace().collect();
        self.matches = self
            .rows
            .iter()
            .enumerate()
            .filter(|(_, r)| {
                if let Some(id) = &exact_id {
                    r.citation.id.as_str() == *id
                        || r.citation.source_id.as_str() == *id
                        || r.citation.event_id.as_str() == *id
                } else {
                    explicit_id.is_none() && terms.iter().all(|t| r.search.contains(t))
                }
            })
            .map(|(i, _)| i)
            .collect();
        self.filtered_query = Some(self.query.clone());
        self.page = 0;
    }

    fn review(&self, app: &Application, index: usize) -> KinforgeResult<(Citation, Event)> {
        let row = self
            .rows
            .get(index)
            .ok_or_else(|| KinforgeError::Validation("Select a citation".into()))?;
        let db = app.database();
        db.atomic(|| {
            if db.get_citation(&row.citation.id)? != row.citation
                || db.get_event(&row.event.id)? != row.event
                || db.get_source(&row.citation.source_id)?.title != row.source_title
                || db.get_event(&self.destination.id)? != self.destination
            {
                return Err(KinforgeError::Validation(
                    "Evidence changed. Refresh the picker and review again.".into(),
                ));
            }
            let people = std::iter::once(&row.event.person_id)
                .chain(row.event.partner_id.iter())
                .chain(row.event.additional_parent_id.iter())
                .map(|id| db.get_person(id).map(|p| (p.id.clone(), p.display_name())))
                .collect::<KinforgeResult<HashMap<_, _>>>()?;
            if participant_label(&row.event, &people)? != row.people {
                return Err(KinforgeError::Validation(
                    "Participant names changed. Refresh the picker.".into(),
                ));
            }
            Ok((row.citation.clone(), self.destination.clone()))
        })
    }

    pub(super) fn ui(&mut self, ui: &mut egui::Ui, app: &Application) -> Option<(Citation, Event)> {
        ui.add(
            egui::TextEdit::singleline(&mut self.query)
                .hint_text("Source, person, date, locator, notes or exact UUID")
                .desired_width(360.0),
        );
        self.filter();
        let pages = self.matches.len().div_ceil(PAGE).max(1);
        ui.horizontal_wrapped(|ui| {
            ui.label(format!(
                "{} matching citations | page {} of {}",
                self.matches.len(),
                self.page + 1,
                pages
            ));
            if ui
                .add_enabled(self.page > 0, egui::Button::new("Previous"))
                .clicked()
            {
                self.page -= 1;
            }
            if ui
                .add_enabled(self.page + 1 < pages, egui::Button::new("Next"))
                .clicked()
            {
                self.page += 1;
            }
            if tracked_action(ui, "Refresh citation results").clicked() {
                match Self::load(app, &self.destination.id) {
                    Ok(mut fresh) => {
                        fresh.query = self.query.clone();
                        fresh.filter();
                        *self = fresh;
                    }
                    Err(e) => self.error = e.to_string(),
                }
            }
        });
        let mut selected = None;
        let start = self.page * PAGE;
        let end = (start + PAGE).min(self.matches.len());
        egui::ScrollArea::vertical()
            .id_salt("citation_picker_rows")
            .max_height(190.0)
            .show(ui, |ui| {
                for &index in &self.matches[start..end] {
                    let row = &self.rows[index];
                    ui.push_id(row.citation.id.to_string(), |ui| {
                        ui.group(|ui| {
                            ui.strong(&row.source_title);
                            ui.label(&row.label);
                            ui.label(format!(
                                "{} | {}",
                                row.citation.page.as_deref().unwrap_or("No locator"),
                                row.citation.confidence
                            ));
                            ui.small(row.citation.id.to_string());
                            if let Some(notes) = &row.citation.notes {
                                let excerpt: String = notes.chars().take(140).collect();
                                ui.label(excerpt).on_hover_text(notes);
                            }
                            if tracked_control(
                                ui.button("Review this citation"),
                                &format!("reuse:{}", row.citation.id),
                            )
                            .clicked()
                            {
                                selected = Some(index);
                            }
                        });
                    });
                }
            });
        if self.matches.is_empty() {
            ui.label("No matching citations from other events.");
        }
        if let Some(index) = selected {
            match self.review(app, index) {
                Ok(value) => return Some(value),
                Err(e) => self.error = e.to_string(),
            }
        }
        if !self.error.is_empty() {
            ui.colored_label(egui::Color32::RED, &self.error);
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_keeps_exact_matches_and_refuses_stale_selection() {
        let app = Application::open_in_memory().unwrap();
        let p = app
            .add_person(Some("Same"), Some("Name"), Sex::Unknown, None)
            .unwrap();
        let q = app
            .add_person(Some("Same"), Some("Name"), Sex::Unknown, None)
            .unwrap();
        let a = app
            .add_event(p.id.clone(), EventType::Birth, None, None, None)
            .unwrap();
        let b = app
            .add_event(q.id.clone(), EventType::Census, None, None, None)
            .unwrap();
        let source = app
            .add_source_record(Source::new("Parish register"))
            .unwrap();
        let first = app
            .add_citation(
                source.id.clone(),
                a.id.clone(),
                Some("folio 7"),
                ConfidenceLevel::Direct,
                Some("L\u{e9}on exact"),
            )
            .unwrap();
        app.add_citation(
            source.id.clone(),
            a.id.clone(),
            Some("folio 8"),
            ConfidenceLevel::Secondary,
            None,
        )
        .unwrap();
        app.add_citation(
            source.id.clone(),
            b.id.clone(),
            Some("folio 7"),
            ConfidenceLevel::Direct,
            None,
        )
        .unwrap();
        let mut picker = Picker::load(&app, &b.id).unwrap();
        picker.query = "REGISTER folio 7 L\u{c9}ON".into();
        picker.filter();
        assert_eq!(picker.matches.len(), 1);
        let index = picker.matches[0];
        picker.query = format!("id:{}", first.id);
        picker.filter();
        assert_eq!(picker.matches, vec![index]);
        picker.query = "id:7".into();
        picker.filter();
        assert!(picker.matches.is_empty());
        assert_eq!(
            picker.review(&app, index).unwrap(),
            (first.clone(), b.clone())
        );
        let mut changed = first.clone();
        changed.notes = Some("Changed".into());
        app.update_citation_checked(&first, changed).unwrap();
        assert!(picker.review(&app, index).is_err());
        picker.query = "not present".into();
        picker.filter();
        assert!(picker.matches.is_empty());
        // More than one result page, without a hard search-result cap.
        for i in 0..(PAGE + 3) {
            app.add_citation(
                source.id.clone(),
                a.id.clone(),
                Some(&format!("extra {i}")),
                ConfidenceLevel::Secondary,
                None,
            )
            .unwrap();
        }
        let mut fresh = Picker::load(&app, &b.id).unwrap();
        fresh.query = "extra".into();
        fresh.filter();
        assert_eq!(fresh.matches.len(), PAGE + 3);
        fresh.page = 1;
        fresh.query = "folio 8".into();
        fresh.filter();
        assert_eq!(fresh.page, 0);
        assert_eq!(fresh.matches.len(), 1);
        let index = fresh.matches[0];
        let mut revised = b.clone();
        revised.notes = Some("New destination evidence".into());
        app.update_event(revised).unwrap();
        assert!(fresh.review(&app, index).is_err());
    }
}
