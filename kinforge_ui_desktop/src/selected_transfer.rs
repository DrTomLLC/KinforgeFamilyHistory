//! Explicit selection and review of a protected local-library transfer.
use eframe::egui;
use kinforge_app::{Application, PreparedSelectedTransfer, SelectedTransferReceipt};
use kinforge_core::models::{Person, PersonId};
use kinforge_import_export::json::ArchiveCounts;
use std::{collections::HashSet, path::PathBuf, thread::JoinHandle, time::Duration};

enum Job {
    Prepare(JoinHandle<Result<PreparedSelectedTransfer, String>>),
    Apply(JoinHandle<Result<SelectedTransferReceipt, String>>),
}

#[derive(Default)]
pub(crate) struct Workspace {
    selected: HashSet<PersonId>,
    query: String,
    selected_only: bool,
    destination: String,
    review: Option<PreparedSelectedTransfer>,
    acknowledged: bool,
    job: Option<Job>,
    receipt: Option<SelectedTransferReceipt>,
    error: Option<String>,
}

impl Workspace {
    pub(crate) fn new(selected: Option<&PersonId>) -> Self {
        let mut state = Self::default();
        state.selected.extend(selected.cloned());
        state
    }

    pub(crate) fn busy(&self) -> bool {
        self.job.is_some()
    }

    // Never open, create or import a library merely because a path is chosen.
    fn choose_destination(&mut self, path: &std::path::Path) {
        if self.busy() || self.review.is_some() || self.receipt.is_some() {
            return;
        }
        match path.to_str() {
            Some(text) if path.is_absolute() && text.trim() == text => {
                self.destination = text.to_owned();
                self.error = None;
            }
            _ => {
                self.error = Some(
                    "Choose an absolute database path that can be represented without alteration."
                        .into(),
                )
            }
        }
    }

    fn accept_dropped_files(&mut self, files: &[egui::DroppedFile]) {
        if files.is_empty() || self.busy() || self.review.is_some() || self.receipt.is_some() {
            return;
        }
        if let [file] = files {
            if let Some(path) = &file.path {
                self.choose_destination(path);
                return;
            }
        }
        self.error = Some("Drop exactly one local database file.".into());
    }

    fn prepare(&mut self, app: &Application) {
        if self.busy() {
            return;
        }
        self.acknowledged = false;
        self.review = None;
        self.error = None;
        let mut ids: Vec<_> = self.selected.iter().cloned().collect();
        ids.sort_by_key(PersonId::as_str);
        let path = PathBuf::from(self.destination.trim());
        if !app.database().is_file_backed() {
            // In-memory fixtures cannot be reopened on another connection.
            match app.prepare_selected_transfer(&ids, &path) {
                Ok(review) => self.review = Some(review),
                Err(error) => self.error = Some(error.to_string()),
            }
            return;
        }
        let config = app.config.clone();
        match std::thread::Builder::new()
            .name("kinforge-transfer-review".into())
            .spawn(move || {
                let source =
                    Application::open_existing_read_only(config).map_err(|e| e.to_string())?;
                source
                    .prepare_selected_transfer(&ids, &path)
                    .map_err(|e| e.to_string())
            }) {
            Ok(job) => self.job = Some(Job::Prepare(job)),
            Err(e) => self.error = Some(format!("Cannot start transfer review: {e}")),
        }
    }

    fn apply(&mut self) -> Result<(), String> {
        if self.busy() || !self.acknowledged {
            return Err("Acknowledge the reviewed exclusions before copying.".into());
        }
        let review = self
            .review
            .take()
            .ok_or("Prepare a transfer review first.")?;
        self.acknowledged = false;
        let job = std::thread::Builder::new()
            .name("kinforge-transfer-copy".into())
            .spawn(move || review.apply_with_receipt().map_err(|e| e.to_string()))
            .map_err(|e| format!("Cannot start transfer: {e}"))?;
        self.job = Some(Job::Apply(job));
        Ok(())
    }

    fn poll(&mut self) {
        let finished = match &self.job {
            Some(Job::Prepare(job)) => job.is_finished(),
            Some(Job::Apply(job)) => job.is_finished(),
            None => false,
        };
        if !finished {
            return;
        }
        match self.job.take().expect("finished transfer job") {
            Job::Prepare(job) => match job.join() {
                Ok(Ok(review)) => self.review = Some(review),
                Ok(Err(error)) => self.error = Some(error),
                Err(_) => self.error = Some("Transfer review worker stopped unexpectedly.".into()),
            },
            Job::Apply(job) => match job.join() {
                Ok(Ok(receipt)) => self.receipt = Some(receipt),
                Ok(Err(error)) => self.error = Some(error),
                Err(_) => self.error = Some("Transfer worker stopped unexpectedly; inspect destination and recovery points before retrying.".into()),
            },
        }
    }

    pub(crate) fn show(
        &mut self,
        root: &mut egui::Ui,
        app: &Application,
        people: &[Person],
        recent: &[PathBuf],
    ) -> Option<String> {
        self.accept_dropped_files(&root.ctx().input(|i| i.raw.dropped_files.clone()));
        self.poll();
        if self.busy() {
            root.ctx().request_repaint_after(Duration::from_millis(100));
            egui::CentralPanel::default().show_inside(root, |ui| {
                ui.heading("Copy selected people");
                ui.spinner();
                ui.label(match self.job.as_ref() {
                    Some(Job::Prepare(_)) => "Preparing read-only transfer review...",
                    _ => "Verifying recovery point and applying the protected transfer...",
                });
                ui.label(
                    "Library changes and closing are disabled while this operation completes.",
                );
            });
            return None;
        }
        if let Some(receipt) = &self.receipt {
            let mut done = false;
            egui::CentralPanel::default().show_inside(root, |ui| {
                ui.heading("Transfer completed");
                ui.label(format!(
                    "Added {} records; skipped {} identical records.",
                    receipt.stats.inserted, receipt.stats.identical
                ));
                ui.label(format!("Destination: {}", receipt.destination.display()));
                if let Some(point) = &receipt.recovery_point {
                    ui.label("Verified pre-transfer recovery point:");
                    ui.label(point.display().to_string());
                    if ui.button("Copy recovery point path").clicked() {
                        ui.ctx().copy_text(point.display().to_string());
                    }
                } else {
                    ui.label("No records changed; no new recovery point required.");
                }
                done = crate::tracked_control(ui.button("Done"), "transfer:done").clicked();
            });
            return done.then(|| {
                format!(
                    "Copied {} records to {}. Source library unchanged.",
                    receipt.stats.inserted,
                    receipt.destination.display()
                )
            });
        }
        let mut cancel = false;
        let mut prepare = false;
        let mut back = false;
        let mut apply = false;
        egui::CentralPanel::default().show_inside(root, |ui| {
            ui.heading("Copy selected people to another library");
            ui.label("Additive transfer only. No existing records are overwritten or deleted.");
            ui.separator();
            egui::ScrollArea::vertical().max_height((ui.available_height() - 112.0).max(80.0)).show(ui, |ui| {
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

                } else {
                    ui.label("Select exact individuals; relatives are not automatically selected.");
                    ui.label(format!("{} selected", self.selected.len()));
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Filter names or IDs");
                        ui.text_edit_singleline(&mut self.query);
                        if ui.button("Clear selection").clicked() { self.selected.clear(); }
                        crate::tracked_control(ui.checkbox(&mut self.selected_only, "Selected only"), "transfer:selected-only");
                    });
                    let query = self.query.trim().to_lowercase();
                    let rows: Vec<_> = people.iter().filter(|p|
                        (!self.selected_only || self.selected.contains(&p.id)) && (query.is_empty() || p.display_name().to_lowercase().contains(&query) || p.id.to_string().contains(&query))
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
                                        changed = crate::tracked_control(ui.checkbox(&mut checked, "").on_hover_text(&label), &format!("transfer:person:{}", person.id)).changed();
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
                    ui.small("Enter the path, drop one database file here, or choose a recent library.");
                    if !recent.is_empty() {
                        let combo = egui::ComboBox::from_id_salt("transfer-recent-destination")
                            .selected_text("Choose recent library")
                            .show_ui(ui, |ui| {
                                for (index, path) in recent.iter().enumerate() {
                                    if path == &app.config.database_path { continue; }
                                    let label = path.display().to_string();
                                    if crate::tracked_control(ui.selectable_label(false, &label).on_hover_text(&label), &format!("transfer:recent:{index}")).clicked() {
                                        self.choose_destination(path);
                                    }
                                }
                            });
                        crate::tracked_control(combo.response, "transfer:recent");
                    }
                    crate::tracked_control(ui.add(egui::TextEdit::singleline(&mut self.destination).desired_width(f32::INFINITY)), "transfer:destination");
                    prepare = crate::tracked_control(ui.add_enabled(!self.selected.is_empty() && !self.destination.trim().is_empty(), egui::Button::new("Review transfer")), "transfer:review").clicked();
                }
                if let Some(error) = &self.error { ui.label(error); }
            });
            ui.separator();
            if self.review.is_some() {
                crate::tracked_control(ui.checkbox(&mut self.acknowledged, "I reviewed the scope, exclusions and privacy implications."), "transfer:acknowledge");
                ui.horizontal_wrapped(|ui| {
                    apply = crate::tracked_control(ui.add_enabled(self.acknowledged, egui::Button::new("Confirm protected copy")), "transfer:confirm").clicked();
                    back = crate::tracked_control(ui.button("Change selection"), "transfer:back").clicked();
                });
            }
            cancel = crate::tracked_control(ui.button("Cancel transfer"), "transfer:cancel").clicked();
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
            if let Err(error) = self.apply() {
                self.error = Some(error);
            }
        }
        if self.busy() {
            root.ctx().request_repaint();
        }
        None
    }
}

impl Drop for Workspace {
    fn drop(&mut self) {
        // Never detach an authorized destination writer during shutdown.
        if let Some(job) = self.job.take() {
            match job {
                Job::Prepare(job) => {
                    let _ = job.join();
                }
                Job::Apply(job) => {
                    let _ = job.join();
                }
            }
        }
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
            row!("Locality assertions", locality_assertions);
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
            row!("Archival repositories", archival_repositories);
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use kinforge_config::Config;
    use kinforge_core::models::Sex;
    #[test]
    fn dropped_destination_is_explicit_and_never_creates_a_library() {
        let dir = std::env::temp_dir();
        let path = dir.join(format!("kf-unopened-{}.db", PersonId::new()));
        let other = dir.join(format!("kf-unopened-{}.db", PersonId::new()));
        let mut state = Workspace::default();
        let file = |path| egui::DroppedFile {
            path: Some(path),
            ..Default::default()
        };
        state.accept_dropped_files(&[file(path.clone())]);
        assert_eq!(state.destination, path.to_str().unwrap());
        assert!(!path.exists());
        assert!(state.review.is_none());
        state.accept_dropped_files(&[file(path.clone()), file(other.clone())]);
        assert!(state.error.is_some());
        assert_eq!(state.destination, path.to_str().unwrap());
        state.choose_destination(std::path::Path::new("relative.db"));
        assert!(state.error.is_some());
        assert_eq!(state.destination, path.to_str().unwrap());
        state.accept_dropped_files(&[egui::DroppedFile::default()]);
        assert!(state.error.is_some());
        assert_eq!(state.destination, path.to_str().unwrap());
        state.choose_destination(&other);
        assert!(state.error.is_none());
        assert_eq!(state.destination, other.to_str().unwrap());
        assert!(!other.exists());
    }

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
        let source = Application::open(Config {
            database_path: dir.join("source.db"),
            backup_on_open: false,
            ..Config::default()
        })
        .unwrap();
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
        state.choose_destination(&path);
        state.prepare(&source);
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while state.busy() {
            assert!(
                std::time::Instant::now() < deadline,
                "review worker did not finish"
            );
            state.poll();
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(state.review.is_some(), "{:?}", state.error);
        let other = dir.join("not-created.db");
        state.accept_dropped_files(&[egui::DroppedFile {
            path: Some(other.clone()),
            ..Default::default()
        }]);
        assert_eq!(state.destination, path.to_str().unwrap());
        assert!(!other.exists());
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
                    .show(ui, &source, std::slice::from_ref(&person), &[])
                    .is_none());
            },
        );
        assert!(state.apply().is_err());
        assert!(destination.list_people().unwrap().is_empty());
        drop(state);
        let mut state = Workspace::new(Some(&person.id));
        state.choose_destination(&path);
        state.prepare(&source);
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while state.busy() {
            assert!(
                std::time::Instant::now() < deadline,
                "review worker did not finish"
            );
            state.poll();
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(state.review.is_some());
        state.acknowledged = true;
        state.apply().unwrap();
        assert!(state.busy());
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while state.busy() {
            assert!(
                std::time::Instant::now() < deadline,
                "worker did not finish"
            );
            state.poll();
            std::thread::sleep(Duration::from_millis(10));
        }
        let receipt = state.receipt.as_ref().expect("committed transfer receipt");
        assert_eq!(receipt.stats.inserted, 1);
        assert!(receipt.recovery_point.as_ref().unwrap().is_file());
        assert_eq!(destination.get_person(&person.id).unwrap(), person);
        assert!(state.apply().is_err());
    }
}
