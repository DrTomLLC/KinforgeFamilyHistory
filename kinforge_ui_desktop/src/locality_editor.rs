//! Append-only locality evidence editor. Drafts retain their reviewed identity.
use super::*;
use kinforge_core::calendar::CivilDate;

#[derive(Default)]
pub(super) struct Editor {
    draft: Option<Draft>,
    error: String,
}
struct Draft {
    original: Place,
    coordinates: bool,
    name: String,
    language: String,
    latitude: String,
    longitude: String,
    uncertainty: String,
    from: String,
    to: String,
    provenance: String,
    notes: String,
}
impl Draft {
    fn new(original: Place) -> Self {
        Self {
            original,
            coordinates: false,
            name: String::new(),
            language: String::new(),
            latitude: String::new(),
            longitude: String::new(),
            uncertainty: String::new(),
            from: String::new(),
            to: String::new(),
            provenance: String::new(),
            notes: String::new(),
        }
    }
    fn record(&self) -> Result<LocalityAssertion, String> {
        let optional = |s: &str| (!s.trim().is_empty()).then(|| s.to_owned());
        let date = |s: &str| {
            if s.trim().is_empty() {
                Ok(None)
            } else {
                CivilDate::parse_iso(s.trim())
                    .map(Some)
                    .map_err(str::to_owned)
            }
        };
        let number = |s: &str| {
            s.trim()
                .parse::<f64>()
                .map_err(|_| "Enter valid decimal coordinates or uncertainty".to_owned())
        };
        let value = if self.coordinates {
            LocalityValue::Coordinates {
                latitude: number(&self.latitude)?,
                longitude: number(&self.longitude)?,
                uncertainty_metres: optional(&self.uncertainty)
                    .map(|s| number(&s))
                    .transpose()?,
            }
        } else {
            LocalityValue::Name {
                text: self.name.clone(),
                language: optional(&self.language),
            }
        };
        let record = LocalityAssertion {
            id: LocalityAssertionId::new(),
            place_id: self.original.id.clone(),
            value,
            from: date(&self.from)?,
            to: date(&self.to)?,
            provenance: self.provenance.clone(),
            notes: optional(&self.notes),
        };
        record.validate().map_err(|e| e.to_string())?;
        Ok(record)
    }
}
impl Editor {
    pub(super) fn has_draft(&self) -> bool {
        self.draft.is_some()
    }
    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        app: &Application,
        place: &Place,
        records: &[LocalityAssertion],
        current: bool,
        allow_new: bool,
    ) {
        let section = ui.collapsing(format!("Sourced names and coordinates ({})",records.len()),|ui|{
            ui.small("Independent assertions, not canonical names or coordinates. Missing dates and uncertainty remain unknown.");
            for record in records {
                ui.group(|ui| {
                    ui.label(record.description());
                    ui.label(record.recorded_period());
                    ui.label(format!("Source: {}",record.provenance));
                    if let Some(notes)=&record.notes {ui.label(notes);}
                });
            }
            if tracked_control(ui.add_enabled(current && allow_new && self.draft.is_none(),egui::Button::new("Add locality assertion")),"locality:add").clicked() {
                self.draft=Some(Draft::new(place.clone())); self.error.clear();
            }
        });
        tracked_control(section.header_response, "locality:section");
        let Some(draft) = self.draft.as_mut() else {
            return;
        };
        ui.group(|ui| {
            ui.label(format!("New assertion for {}", draft.original.name));
            ui.horizontal(|ui| {
                ui.selectable_value(&mut draft.coordinates, false, "Recorded name");
                ui.selectable_value(&mut draft.coordinates, true, "Coordinates");
            });
            if draft.coordinates {
                ui.label("Latitude / longitude (WGS84 decimal degrees)");
                ui.text_edit_singleline(&mut draft.latitude);
                ui.text_edit_singleline(&mut draft.longitude);
                ui.label("Uncertainty in metres (optional)");
                ui.text_edit_singleline(&mut draft.uncertainty);
            } else {
                ui.label("Original name or spelling");
                tracked_control(ui.text_edit_singleline(&mut draft.name), "locality:name");
                ui.label("Language or script (optional)");
                tracked_control(
                    ui.text_edit_singleline(&mut draft.language),
                    "locality:language",
                );
            }
            ui.label("First and last recorded dates (YYYY-MM-DD; optional)");
            tracked_control(ui.text_edit_singleline(&mut draft.from), "locality:from");
            tracked_control(ui.text_edit_singleline(&mut draft.to), "locality:to");
            ui.label("Source provenance (required)");
            tracked_control(
                ui.text_edit_multiline(&mut draft.provenance),
                "locality:source",
            );
            ui.label("Uncertainty / interpretation notes (optional)");
            ui.text_edit_multiline(&mut draft.notes);
        });
        let cancel =
            tracked_control(ui.button("Cancel locality assertion"), "locality:cancel").clicked();
        let save = tracked_control(
            ui.add_enabled(
                current && draft.original == *place,
                egui::Button::new("Save locality assertion"),
            ),
            "locality:save",
        )
        .clicked();
        if cancel {
            self.draft = None;
            self.error.clear();
        } else if save {
            match draft.record().and_then(|record| {
                app.add_locality_assertion(&draft.original, &record)
                    .map_err(|e| e.to_string())
            }) {
                Ok(()) => {
                    self.draft = None;
                    self.error.clear();
                }
                Err(e) => self.error = e,
            }
        }
        if !self.error.is_empty() {
            ui.colored_label(egui::Color32::LIGHT_RED, &self.error);
        }
    }
}
