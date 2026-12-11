//! Explicit structured repository editing, independent from recorded source text.
use super::*;

pub(super) struct Edit {
    original: Option<RepositoryRecord>,
    draft: RepositoryRecord,
    confirm_delete: bool,
}

impl Edit {
    pub(super) fn new(original: Option<RepositoryRecord>) -> Self {
        let draft = original
            .clone()
            .unwrap_or_else(|| RepositoryRecord::new(""));
        Self {
            original,
            draft,
            confirm_delete: false,
        }
    }

    /// Return true on cancel or successful commit.
    pub(super) fn show(
        &mut self,
        root: &mut egui::Ui,
        app: &Application,
        status: &mut String,
    ) -> bool {
        let mut save = false;
        let mut cancel = false;
        let mut delete = false;
        egui::CentralPanel::default().show_inside(root, |ui| {
            ui.heading("Archival repository identity");
            ui.small("Record the institution and sourced contact information separately from the verbatim repository wording in each source.");
            ui.monospace(self.draft.id.as_str());
            egui::ScrollArea::vertical().max_height((ui.available_height()-105.).max(80.)).show(ui, |ui| {
                macro_rules! field {
                    ($label:literal, $field:ident) => {
                        ui.label($label);
                        tracked_control(ui.text_edit_singleline(&mut self.draft.$field),concat!("repo-record:",stringify!($field)));
                    };
                }
                field!("Institution name (required)", name);
                ui.label("Street address");
                tracked_control(ui.text_edit_multiline(&mut self.draft.street_address),"repo-record:street_address");
                field!("Locality", locality);
                field!("Region / state", region);
                field!("Postal code", postal_code);
                field!("Country", country);
                field!("Telephone", telephone);
                field!("Email", email);
                field!("Website", website);
                ui.label("Evidence / provenance (required)");
                tracked_control(ui.text_edit_multiline(&mut self.draft.provenance),"repo-record:provenance");
            });
            ui.horizontal_wrapped(|ui| {
                save = tracked_control(ui.button("Save repository"),"repo-record:save").clicked();
                cancel = tracked_control(ui.button("Cancel"),"repo-record:cancel").clicked();
            });
            if self.original.is_some() {
                ui.horizontal_wrapped(|ui| {
                    tracked_control(ui.checkbox(&mut self.confirm_delete,"Review removal of this unlinked identity"),"repo-record:ack-delete");
                    delete = tracked_control(ui.add_enabled(self.confirm_delete,egui::Button::new("Remove with recovery")),"repo-record:delete").clicked();
                });
            }
            ui.label(status.as_str());
        });
        if cancel {
            return true;
        }
        let result = if delete {
            app.delete_archival_repository_checked(
                self.original.as_ref().expect("existing repository"),
            )
            .map(|_| ())
        } else if save {
            match &self.original {
                Some(original) => {
                    app.update_archival_repository_checked(original, self.draft.clone())
                }
                None => app.add_archival_repository(self.draft.clone()),
            }
            .map(|_| ())
        } else {
            return false;
        };
        match result {
            Ok(()) => {
                *status = "Archival repository updated.".into();
                true
            }
            Err(error) => {
                *status = error.to_string();
                false
            }
        }
    }
}

pub(super) fn picker(ui: &mut egui::Ui, app: &Application, id: &mut Option<RepositoryId>) {
    ui.label("Reviewed archival identity (optional)");
    match app.database().list_archival_repositories() {
        Ok(records) => {
            let label = id
                .as_ref()
                .map(|id| {
                    records
                        .iter()
                        .find(|r| &r.id == id)
                        .map(|r| format!("{} ({})", r.name, r.id))
                        .unwrap_or_else(|| format!("Missing repository {id}"))
                })
                .unwrap_or_else(|| "No identity linked".into());
            let response = egui::ComboBox::from_id_salt("source-repository-identity")
                .selected_text(label)
                .show_ui(ui, |ui| {
                    tracked_control(
                        ui.selectable_value(id, None, "No identity linked"),
                        "repo-record:unlink",
                    );
                    for record in records {
                        let key = format!("repo-record:choose:{}", record.id);
                        tracked_control(
                            ui.selectable_value(
                                id,
                                Some(record.id.clone()),
                                format!("{} | {} ({})", record.name, record.locality, record.id),
                            ),
                            &key,
                        );
                    }
                });
            tracked_control(response.response, "repo-record:picker");
        }
        Err(error) => {
            ui.colored_label(egui::Color32::RED, error.to_string());
        }
    }
    ui.small(
        "Link only after reviewing the source and repository identity; recorded text is preserved.",
    );
}
