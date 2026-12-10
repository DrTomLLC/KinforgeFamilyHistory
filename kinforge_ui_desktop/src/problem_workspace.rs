//! Explicit, read-only review of recorded family integrity findings.
//! Review snapshots are never silently converted into record corrections.
use eframe::egui;
use kinforge_app::Application;
use kinforge_core::models::{EventId, Person, PersonId, RelationshipId};
use kinforge_reports::family_integrity::{review_family_integrity, FamilyIssueKind, FamilyReview};
use std::collections::HashMap;

const PAGE_SIZE: usize = 20;
const KINDS: [FamilyIssueKind; 8] = [
    FamilyIssueKind::DuplicateRelationship,
    FamilyIssueKind::AmbiguousBiologicalParents,
    FamilyIssueKind::BiologicalCycle,
    FamilyIssueKind::DisconnectedPerson,
    FamilyIssueKind::ConflictingExactBirthDates,
    FamilyIssueKind::ConflictingExactDeathDates,
    FamilyIssueKind::DeathBeforeBirth,
    FamilyIssueKind::ParentBornAfterChild,
];

pub(crate) enum Action {
    Person(PersonId),
    Event(EventId),
    Relationship(RelationshipId),
}

#[derive(Default)]
pub(crate) struct Workspace {
    review: Option<FamilyReview>,
    filter: Option<FamilyIssueKind>,
    page: usize,
    pub(crate) error: Option<String>,
}

impl Workspace {
    pub(crate) fn refresh(&mut self, app: &Application) {
        self.page = 0;
        self.error = None;
        match review_family_integrity(app.database()) {
            Ok(review) => self.review = Some(review),
            Err(error) => {
                self.review = None;
                self.error = Some(format!("Review failed: {error}"));
            }
        }
    }

    pub(crate) fn show(
        &mut self,
        ui: &mut egui::Ui,
        app: &Application,
        people: &[Person],
        editing: bool,
    ) -> Option<Action> {
        ui.heading("Family integrity review");
        ui.label("Review recorded links and exact-date conflicts. Findings are research prompts, not automatic corrections or proof conclusions.");
        if crate::tracked_control(
            ui.add_enabled(!editing, egui::Button::new("Run / refresh review")),
            "problems:refresh",
        )
        .clicked()
        {
            self.refresh(app);
        }
        if let Some(error) = &self.error {
            ui.label(egui::RichText::new(error).strong());
        }
        let Some(review) = &self.review else {
            ui.label("Run a review to inspect this library. No records will be modified.");
            return None;
        };
        ui.label(format!(
            "{} people · {} relationships · {} events checked · {} findings",
            review.people_checked,
            review.relationships_checked,
            review.events_checked,
            review.issues.len()
        ));
        ui.small("Snapshot from the last review. Refresh after editing or importing records. Opening a record reads its current stored value.");
        let previous = self.filter;
        egui::ComboBox::from_id_salt("problem_category")
            .selected_text(
                self.filter
                    .map(FamilyIssueKind::label)
                    .unwrap_or("All categories"),
            )
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut self.filter, None, "All categories");
                for kind in KINDS {
                    let count = review
                        .issues
                        .iter()
                        .filter(|issue| issue.kind == kind)
                        .count();
                    ui.selectable_value(
                        &mut self.filter,
                        Some(kind),
                        format!("{} ({count})", kind.label()),
                    );
                }
            });
        if previous != self.filter {
            self.page = 0;
        }
        let matches: Vec<_> = review
            .issues
            .iter()
            .enumerate()
            .filter(|(_, issue)| self.filter.is_none_or(|kind| kind == issue.kind))
            .collect();
        if matches.is_empty() {
            ui.label("No findings in this category.");
            return None;
        }
        let pages = matches.len().div_ceil(PAGE_SIZE);
        self.page = self.page.min(pages - 1);
        ui.horizontal(|ui| {
            if ui
                .add_enabled(self.page > 0, egui::Button::new("Previous"))
                .clicked()
            {
                self.page -= 1;
            }
            ui.label(format!(
                "Page {} of {} · {} findings",
                self.page + 1,
                pages,
                matches.len()
            ));
            if ui
                .add_enabled(self.page + 1 < pages, egui::Button::new("Next"))
                .clicked()
            {
                self.page += 1;
            }
        });
        let names: HashMap<_, _> = people.iter().map(|p| (&p.id, p)).collect();
        let mut action = None;
        egui::ScrollArea::vertical()
            .id_salt("problem_findings")
            .show(ui, |ui| {
                for &(index, issue) in matches.iter().skip(self.page * PAGE_SIZE).take(PAGE_SIZE) {
                    ui.push_id(index, |ui| {
                        ui.group(|ui| {
                            ui.strong(issue.kind.label());
                            ui.label(&issue.detail);
                            for id in &issue.people {
                                let name = names
                                    .get(id)
                                    .map(|p| p.display_name())
                                    .unwrap_or_else(|| "Record unavailable".into());
                                if crate::tracked_control(
                                    ui.add_enabled(
                                        !editing,
                                        egui::Button::new(format!(
                                            "Open {name} [{}]",
                                            &id.as_str()[..8]
                                        )),
                                    ),
                                    &format!("problems:{index}:person:{id}"),
                                )
                                .on_hover_text(id.as_str())
                                .clicked()
                                {
                                    action = Some(Action::Person(id.clone()));
                                }
                            }
                            for id in &issue.events {
                                if crate::tracked_control(
                                    ui.add_enabled(
                                        !editing,
                                        egui::Button::new(format!(
                                            "Review event [{}]",
                                            &id.as_str()[..8]
                                        )),
                                    ),
                                    &format!("problems:{index}:event:{id}"),
                                )
                                .on_hover_text(id.as_str())
                                .clicked()
                                {
                                    action = Some(Action::Event(id.clone()));
                                }
                            }
                            for id in &issue.relationships {
                                if crate::tracked_control(
                                    ui.add_enabled(
                                        !editing,
                                        egui::Button::new(format!(
                                            "Review relationship [{}]",
                                            &id.as_str()[..8]
                                        )),
                                    ),
                                    &format!("problems:{index}:relationship:{id}"),
                                )
                                .on_hover_text(id.as_str())
                                .clicked()
                                {
                                    action = Some(Action::Relationship(id.clone()));
                                }
                            }
                        });
                    });
                    ui.add_space(6.0);
                }
            });
        action
    }
}
