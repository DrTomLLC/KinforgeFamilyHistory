use eframe::egui;
use kinforge_app::Application;
use kinforge_core::{models::*, KinforgeError, KinforgeResult};
use kinforge_storage::{FtsPage, FtsResult};

#[derive(Default)]
pub(crate) struct Workspace {
    pub query: String,
    executed: String,
    pub page: Option<FtsPage>,
    pub error: Option<String>,
    titles: Vec<String>,
}
pub(crate) enum Action {
    Person(PersonId),
    Event(Event),
    Source(SourceId),
    Place(Place),
}
const PAGE_SIZE: u32 = 25;
impl Workspace {
    pub(crate) fn run(&mut self, app: &Application, offset: u64) {
        self.error = None;
        self.page = None;
        self.titles.clear();
        if offset == 0 {
            self.executed = self.query.trim().to_owned();
        }
        if self.executed.is_empty() {
            self.error = Some("Enter a search term.".into());
            return;
        }
        match app.search_fulltext_page(&self.executed, PAGE_SIZE, offset) {
            Ok(page) => {
                self.titles = page
                    .results
                    .iter()
                    .map(|hit| {
                        Self::title(app, hit).unwrap_or_else(|_| "Record unavailable".into())
                    })
                    .collect();
                self.page = Some(page);
            }
            Err(error) => self.error = Some(format!("Search failed: {error}")),
        }
    }
    fn title(app: &Application, hit: &FtsResult) -> KinforgeResult<String> {
        match hit.entity_type.as_str() {
            "event" => {
                let id = EventId::from_str(&hit.entity_id)
                    .map_err(|e| KinforgeError::Validation(e.to_string()))?;
                let event = app.get_event(&id)?;
                let person = app.get_person(&event.person_id)?;
                Ok(format!("{} — {}", person.display_name(), event.event_type))
            }
            _ => match Self::resolve(app, hit)? {
                Action::Person(id) => Ok(app.get_person(&id)?.display_name()),
                Action::Event(event) => Ok(event.event_type.to_string()),
                Action::Source(id) => Ok(app.get_source(&id)?.title),
                Action::Place(place) => Ok(place.name),
            },
        }
    }

    pub(crate) fn resolve(app: &Application, hit: &FtsResult) -> KinforgeResult<Action> {
        match hit.entity_type.as_str() {
            "person" => {
                let id = PersonId::from_str(&hit.entity_id)
                    .map_err(|e| KinforgeError::Validation(e.to_string()))?;
                app.get_person(&id)?;
                Ok(Action::Person(id))
            }
            "event" => {
                let id = EventId::from_str(&hit.entity_id)
                    .map_err(|e| KinforgeError::Validation(e.to_string()))?;
                let event = app.get_event(&id)?;
                app.get_person(&event.person_id)?;
                Ok(Action::Event(event))
            }
            "source" => {
                let id = SourceId::from_str(&hit.entity_id)
                    .map_err(|e| KinforgeError::Validation(e.to_string()))?;
                app.get_source(&id)?;
                Ok(Action::Source(id))
            }
            "place" => {
                let id = PlaceId::from_str(&hit.entity_id)
                    .map_err(|e| KinforgeError::Validation(e.to_string()))?;
                Ok(Action::Place(app.get_place(&id)?))
            }
            _ => Err(KinforgeError::Validation(
                "Unsupported search result type".into(),
            )),
        }
    }
    pub(crate) fn show(&mut self, ui: &mut egui::Ui, app: &Application) -> Option<Action> {
        ui.heading("Library text search");
        ui.small("Search recorded names, notes, events, sources and places. FTS phrases, AND, OR and prefix syntax are supported. Evidence assertions and original document text have separate research tools.");
        let submitted = ui
            .horizontal(|ui| {
                let response = ui.add(
                    egui::TextEdit::singleline(&mut self.query)
                        .hint_text("Search indexed library text")
                        .desired_width((ui.available_width() - 110.).max(40.)),
                );
                crate::tracked_control(ui.button("Search"), "Search library").clicked()
                    || (response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
            })
            .inner;
        if submitted {
            self.run(app, 0);
        }
        if let Some(error) = &self.error {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
        let mut next = None;
        let mut action = None;
        if let Some(page) = &self.page {
            ui.separator();
            let changed = self.query.trim() != self.executed;
            if changed {
                ui.small("Search text changed. Press Search to refresh results.");
            }
            let end = page.offset + page.results.len() as u64;
            ui.horizontal_wrapped(|ui| {
                if page.total == 0 {
                    ui.label(format!("No matching fragments for '{}'.", self.executed));
                } else if page.results.is_empty() {
                    ui.label(format!(
                        "No fragments on this page; {} total matches.",
                        page.total
                    ));
                } else {
                    ui.strong(format!(
                        "{}–{} of {} matching fragments",
                        page.offset + 1,
                        end,
                        page.total
                    ));
                }
                if ui
                    .add_enabled(!changed && page.offset > 0, egui::Button::new("Previous"))
                    .clicked()
                {
                    next = Some(page.offset.saturating_sub(u64::from(PAGE_SIZE)));
                }
                if ui
                    .add_enabled(
                        !changed && end < page.total && !page.results.is_empty(),
                        egui::Button::new("Next"),
                    )
                    .clicked()
                {
                    next = Some(end);
                }
            });
            ui.small("Results reflect the last search. Repeat after edits to refresh counts.");
            egui::ScrollArea::vertical()
                .id_salt("library_fulltext_results")
                .show(ui, |ui| {
                    for (index, hit) in page.results.iter().enumerate() {
                        ui.push_id(index, |ui| {
                            ui.group(|ui| {
                                ui.set_min_width(ui.available_width());
                                ui.strong(
                                    self.titles
                                        .get(index)
                                        .map(String::as_str)
                                        .unwrap_or("Record unavailable"),
                                );
                                ui.horizontal_wrapped(|ui| {
                                    ui.small(format!(
                                        "{} · {}",
                                        hit.entity_type,
                                        hit.entity_id.get(..8).unwrap_or(&hit.entity_id)
                                    ));
                                    let label = match hit.entity_type.as_str() {
                                        "person" => "Open profile",
                                        "event" => "Open event",
                                        "source" => "Open source",
                                        "place" => "Open place details",
                                        _ => "Open record",
                                    };
                                    if crate::tracked_control(
                                        ui.button(label),
                                        &format!("search-hit:{index}"),
                                    )
                                    .clicked()
                                    {
                                        action = Some(Self::resolve(app, hit));
                                    }
                                });
                                ui.add(egui::Label::new(&hit.snippet).wrap());
                            });
                        });
                    }
                });
        }
        if let Some(offset) = next {
            self.run(app, offset);
        }
        match action {
            Some(Ok(a)) => Some(a),
            Some(Err(e)) => {
                self.error = Some(format!("Record unavailable: {e}. Search again."));
                None
            }
            None => None,
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn blank_invalid_and_paginated_searches_resolve_exact_people() {
        let app = Application::open_in_memory().unwrap();
        let mut expected = std::collections::HashSet::new();
        for i in 0..31 {
            let p = app
                .add_person(
                    Some(&format!("Sample{i}")),
                    Some("Searchfixture"),
                    Sex::Unknown,
                    None,
                )
                .unwrap();
            expected.insert(p.id);
        }
        let mut search = Workspace::default();
        search.run(&app, 0);
        assert!(search.error.is_some() && search.page.is_none());
        search.query = "Searchfixture".into();
        search.run(&app, 0);
        assert_eq!(search.page.as_ref().unwrap().total, 31);
        let mut found = std::collections::HashSet::new();
        for offset in [0, 25] {
            search.run(&app, offset);
            for hit in &search.page.as_ref().unwrap().results {
                let Action::Person(id) = Workspace::resolve(&app, hit).unwrap() else {
                    panic!("wrong target")
                };
                assert!(found.insert(id));
            }
        }
        assert_eq!(found, expected);
        search.query = "\"".into();
        search.run(&app, 0);
        assert!(search.error.is_some() && search.page.is_none());
    }
}
