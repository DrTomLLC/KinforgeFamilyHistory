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

/// The legacy picker stays available until the user explicitly starts an
/// ordered holding list. No inferred repository links are created.
pub(super) fn edit_holdings(ui: &mut egui::Ui, app: &Application, source: &mut Source) {
    if source.repository_holdings.is_empty() {
        picker(ui, app, &mut source.repository_id);
        if let Some(id) = source.repository_id.clone() {
            if tracked_control(ui.button("Manage structured holdings"), "holding:start").clicked() {
                source.set_repository_holdings(vec![RepositoryHolding::new(id)]);
            }
        }
        return;
    }
    let records = match app.database().list_archival_repositories() {
        Ok(records) => records,
        Err(error) => {
            ui.colored_label(egui::Color32::RED, error.to_string());
            return;
        }
    };
    ui.heading("Repository holdings");
    ui.small("The first holding is the primary link. Source wording stays separate. Changes are saved through the reviewed source editor.");
    let mut remove = None;
    let mut swap = None;
    let count = source.repository_holdings.len();
    egui::ScrollArea::vertical()
        .max_height(300.)
        .id_salt("source-holdings")
        .show(ui, |ui| {
            for (i, holding) in source.repository_holdings.iter_mut().enumerate() {
                ui.push_id(("holding", i), |ui| {
                    ui.group(|ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.strong(format!("Holding {}", i + 1));
                            if ui.add_enabled(i > 0, egui::Button::new("Up")).clicked() {
                                swap = Some((i, i - 1));
                            }
                            if ui
                                .add_enabled(i + 1 < count, egui::Button::new("Down"))
                                .clicked()
                            {
                                swap = Some((i, i + 1));
                            }
                            if tracked_control(
                                ui.button("Remove holding"),
                                &format!("holding:remove:{i}"),
                            )
                            .clicked()
                            {
                                remove = Some(i);
                            }
                        });
                        let label = records
                            .iter()
                            .find(|r| r.id == holding.repository_id)
                            .map(|r| format!("{} | {} ({})", r.name, r.locality, r.id))
                            .unwrap_or_else(|| {
                                format!("Missing repository {}", holding.repository_id)
                            });
                        egui::ComboBox::from_id_salt("repository")
                            .selected_text(label)
                            .show_ui(ui, |ui| {
                                for record in &records {
                                    tracked_control(
                                        ui.selectable_value(
                                            &mut holding.repository_id,
                                            record.id.clone(),
                                            format!(
                                                "{} | {} ({})",
                                                record.name, record.locality, record.id
                                            ),
                                        ),
                                        &format!("holding:repo:{i}:{}", record.id),
                                    );
                                }
                            });
                        let mut remove_call = None;
                        for (j, call) in holding.call_numbers.iter_mut().enumerate() {
                            ui.push_id(j, |ui| {
                                ui.label("Call number");
                                tracked_control(
                                    ui.text_edit_multiline(&mut call.number),
                                    &format!("holding:call:{i}:{j}"),
                                );
                                let mut remove_media = None;
                                for (k, media) in call.media_types.iter_mut().enumerate() {
                                    ui.horizontal(|ui| {
                                        ui.label("Media type");
                                        tracked_control(
                                            ui.text_edit_singleline(media),
                                            &format!("holding:media:{i}:{j}:{k}"),
                                        );
                                        if ui.button("Remove type").clicked() {
                                            remove_media = Some(k);
                                        }
                                    });
                                }
                                if let Some(k) = remove_media {
                                    call.media_types.remove(k);
                                }
                                if tracked_control(
                                    ui.button("Add media type"),
                                    &format!("holding:add-media:{i}:{j}"),
                                )
                                .clicked()
                                {
                                    call.media_types.push(String::new());
                                }
                                if ui.button("Remove call number").clicked() {
                                    remove_call = Some(j);
                                }
                            });
                        }
                        if let Some(j) = remove_call {
                            holding.call_numbers.remove(j);
                        }
                        if tracked_control(
                            ui.button("Add call number"),
                            &format!("holding:add-call:{i}"),
                        )
                        .clicked()
                        {
                            holding.call_numbers.push(RepositoryCallNumber {
                                number: String::new(),
                                media_types: Vec::new(),
                            });
                        }
                        ui.horizontal(|ui| {
                            ui.label("Holding notes");
                            if holding.notes.is_none() && ui.button("Add notes").clicked() {
                                holding.notes = Some(String::new());
                            } else if holding.notes.is_some() && ui.button("Remove notes").clicked()
                            {
                                holding.notes = None;
                            }
                        });
                        if let Some(notes) = &mut holding.notes {
                            ui.text_edit_multiline(notes);
                        }
                    });
                });
            }
        });
    if let Some(i) = remove {
        source.repository_holdings.remove(i);
    } else if let Some((a, b)) = swap {
        source.repository_holdings.swap(a, b);
    }
    egui::ComboBox::from_id_salt("add-holding")
        .selected_text("Add holding: choose exact repository")
        .show_ui(ui, |ui| {
            for record in &records {
                if tracked_control(
                    ui.button(format!(
                        "{} | {} ({})",
                        record.name, record.locality, record.id
                    )),
                    &format!("holding:add:{}", record.id),
                )
                .clicked()
                {
                    source
                        .repository_holdings
                        .push(RepositoryHolding::new(record.id.clone()));
                }
            }
        });
    source.repository_id = source
        .repository_holdings
        .first()
        .map(|h| h.repository_id.clone());
}
