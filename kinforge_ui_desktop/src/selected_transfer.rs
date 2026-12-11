//! Explicit selection and review of a protected local-library transfer.
use eframe::egui;
use kinforge_app::{Application, PreparedSelectedTransfer};
use kinforge_core::models::{Person, PersonId};
use kinforge_import_export::json::ArchiveCounts;
use std::{collections::HashSet, path::Path};

#[derive(Default)]
pub(crate) struct Workspace {
    selected: HashSet<PersonId>,
    query: String,
    destination: String,
    review: Option<PreparedSelectedTransfer>,
    acknowledged: bool,
    error: Option<String>,
}

impl Workspace {
    pub(crate) fn new(selected: Option<&PersonId>) -> Self {
        let mut state = Self::default();
        state.selected.extend(selected.cloned());
        state
    }

    fn prepare(&mut self, app: &Application) {
        self.acknowledged = false;
        let mut ids: Vec<_> = self.selected.iter().cloned().collect();
        ids.sort_by_key(PersonId::as_str);
        match app.prepare_selected_transfer(&ids, Path::new(self.destination.trim())) {
            Ok(review) => {
                self.review = Some(review);
                self.error = None;
            }
            Err(error) => {
                self.review = None;
                self.error = Some(error.to_string());
            }
        }
    }

    fn apply(&mut self) -> Result<String, String> {
        if !self.acknowledged {
            return Err("Acknowledge the reviewed exclusions before copying.".into());
        }
        let review = self
            .review
            .take()
            .ok_or("Prepare a transfer review first.")?;
        self.acknowledged = false;
        let destination = review.destination_path().display().to_string();
        review.apply().map(|stats| format!(
            "Copied {} records; {} identical records skipped. Destination: {}. Source library unchanged.",
            stats.inserted, stats.identical, destination
        )).map_err(|e| e.to_string())
    }

    pub(crate) fn show(
        &mut self,
        root: &mut egui::Ui,
        app: &Application,
        people: &[Person],
    ) -> Option<String> {
        let mut cancel = false;
        let mut prepare = false;
        let mut back = false;
        let mut apply = false;
        egui::CentralPanel::default().show_inside(root, |ui| {
            ui.heading("Copy selected people to another library");
            ui.label("Additive transfer only. No existing records are overwritten or deleted.");
            ui.separator();
            egui::ScrollArea::vertical().show(ui, |ui| {
                if let Some(review) = &self.review {
                    ui.heading("Review transfer");
                    ui.collapsing("Exact reviewed individuals", |ui| {
                        egui::ScrollArea::vertical().id_salt("reviewed-persons").max_height(160.0)
                            .show_rows(ui, 22.0, review.people().len(), |ui, rows| {
                                for index in rows {
                                    let person = &review.people()[index];
                                    ui.add(egui::Label::new(format!("{}  ({})", person.display_name(), person.id)).truncate());
                                }
                            });
                    });
                    ui.label(format!("Destination: {}", review.destination_path().display()));
                    let report = review.report();
                    ui.label(format!("{} records to add; {} identical records to skip.", review.reconciliation().inserted, review.reconciliation().identical));
                    ui.small("Excluded counts refer to the whole source library.");
                    show_counts(ui, &report.included, &report.excluded);
                    ui.label(format!("Crossing relationships: {}; crossing joint events: {}; shared attachments withheld: {}.", report.crossing_relationships, report.crossing_events, report.shared_media_excluded));
                    ui.label(format!("Managed original bytes included: {}", report.selected_original_bytes));
                    ui.label("Research cases and groups are not copied. External files are not copied. Included notes, sources and documents are not redacted.");
                    ui.label("Destination changes require a fresh review. A recovery point is required before additions are committed.");
                    ui.checkbox(&mut self.acknowledged, "I reviewed the scope, exclusions and privacy implications.");
                    ui.horizontal_wrapped(|ui| {
                        apply = ui.add_enabled(self.acknowledged, egui::Button::new("Confirm protected copy")).clicked();
                        back = ui.button("Change selection").clicked();
                    });
                } else {
                    ui.label("Select exact individuals; relatives are not automatically selected.");
                    ui.label(format!("{} selected", self.selected.len()));
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Filter names or IDs");
                        ui.text_edit_singleline(&mut self.query);
                        if ui.button("Clear selection").clicked() { self.selected.clear(); }
                    });
                    let query = self.query.trim().to_lowercase();
                    let rows: Vec<_> = people.iter().filter(|p|
                        query.is_empty() || p.display_name().to_lowercase().contains(&query) || p.id.to_string().contains(&query)
                    ).collect();
                    egui::ScrollArea::vertical().id_salt("transfer-people").max_height(290.0)
                        .show_rows(ui, 24.0, rows.len(), |ui, range| {
                            for index in range {
                                let person = rows[index];
                                ui.push_id(person.id.to_string(), |ui| {
                                    let mut checked = self.selected.contains(&person.id);
                                    let mut changed = false;
                                    let label = format!("{}  ({})", person.display_name(), person.id);
                                    ui.horizontal(|ui| {
                                        changed = ui.checkbox(&mut checked, "").on_hover_text(&label).changed();
                                        ui.add(egui::Label::new(&label).truncate()).on_hover_text(&label);
                                    });
                                    if changed {
                                        if checked { self.selected.insert(person.id.clone()); }
                                        else { self.selected.remove(&person.id); }
                                    }
                                });
                            }
                        });
                    ui.label("Destination: existing local Kinforge database file");
                    ui.add(egui::TextEdit::singleline(&mut self.destination).desired_width(f32::INFINITY));
                    prepare = ui.add_enabled(!self.selected.is_empty() && !self.destination.trim().is_empty(), egui::Button::new("Review transfer")).clicked();
                }
                if let Some(error) = &self.error { ui.label(error); }
                cancel = ui.button("Cancel transfer").clicked();
            });
        });
        if cancel {
            return Some("Transfer cancelled; no records copied.".into());
        }
        if back {
            self.review = None;
            self.acknowledged = false;
            self.error = None;
        }
        if prepare {
            self.prepare(app);
        }
        if apply {
            match self.apply() {
                Ok(status) => return Some(status),
                Err(error) => self.error = Some(error),
            }
        }
        None
    }
}

fn show_counts(ui: &mut egui::Ui, included: &ArchiveCounts, excluded: &ArchiveCounts) {
    egui::Grid::new("transfer-counts")
        .striped(true)
        .show(ui, |ui| {
            ui.strong("Record type");
            ui.strong("Included");
            ui.strong("Excluded");
            ui.end_row();
            macro_rules! row {
                ($label:literal, $field:ident) => {
                    ui.label($label);
                    ui.label(included.$field.to_string());
                    ui.label(excluded.$field.to_string());
                    ui.end_row();
                };
            }
            row!("People", people);
            row!("Relationships", relationships);
            row!("Events", events);
            row!("Places", places);
            row!("Jurisdictions", jurisdictions);
            row!("Sources", sources);
            row!("Citations", citations);
            row!("Claims", claims);
            row!("Tasks", tasks);
            row!("Media", media);
            row!("Media links", media_links);
            row!("Managed originals", originals);
            row!("Research cases", research_cases);
            row!("Groups", person_groups);
            row!("Group memberships", person_group_members);
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use kinforge_config::Config;
    use kinforge_core::models::Sex;
    #[test]
    fn review_requires_acknowledgment_and_can_be_cancelled_without_copying() {
        let dir = std::env::temp_dir().join(format!("kf-transfer-ui-{}", PersonId::new()));
        std::fs::create_dir(&dir).unwrap();
        struct Cleanup(std::path::PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let _cleanup = Cleanup(dir.clone());
        let source = Application::open_in_memory().unwrap();
        let person = source
            .add_person(Some("Selected"), None, Sex::Unknown, None)
            .unwrap();
        let path = dir.join("destination.db");
        let destination = Application::open(Config {
            database_path: path.clone(),
            backup_on_open: false,
            ..Config::default()
        })
        .unwrap();
        let mut state = Workspace::new(Some(&person.id));
        state.destination = path.display().to_string();
        state.prepare(&source);
        assert!(state.review.is_some(), "{:?}", state.error);
        assert_eq!(
            state.review.as_ref().unwrap().people(),
            std::slice::from_ref(&person)
        );
        let ctx = egui::Context::default();
        let _ = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1100., 850.),
                )),
                ..Default::default()
            },
            |ui| {
                assert!(state
                    .show(ui, &source, std::slice::from_ref(&person))
                    .is_none());
            },
        );
        assert!(state.apply().is_err());
        assert!(destination.list_people().unwrap().is_empty());
        drop(state);
        let mut state = Workspace::new(Some(&person.id));
        state.destination = path.display().to_string();
        state.prepare(&source);
        assert!(state.review.is_some());
        state.acknowledged = true;
        assert!(state.apply().unwrap().contains("Copied 1 records"));
        assert_eq!(destination.get_person(&person.id).unwrap(), person);
        assert!(state.apply().is_err());
    }
}
