use super::*;

#[cfg(test)]
use crate::event_order::sort_events;

#[derive(Default)]
pub(crate) struct Portrait {
    loaded: Option<PersonId>,
    result: Option<Result<(String, egui::TextureHandle), String>>,
}

impl Portrait {
    pub(crate) fn invalidate(&mut self) {
        self.loaded = None;
        self.result = None;
    }
    fn load(&mut self, app: &Application, person: &PersonId, ctx: &egui::Context) {
        self.loaded = Some(person.clone());
        self.result = Some((|| {
            let records = app
                .list_media_for_person(person)
                .map_err(|e| e.to_string())?;
            let originals = app.list_original_info().map_err(|e| e.to_string())?;
            for photo in records.iter().filter(|m| m.media_type == MediaType::Photo) {
                if !originals.iter().any(|o| o.media_id == photo.id) {
                    continue;
                }
                let original = app
                    .database()
                    .get_original(&photo.id)
                    .map_err(|e| e.to_string())?;
                if !original.bytes.starts_with(b"\x89PNG\r\n\x1a\n")
                    && !original.bytes.starts_with(b"\xff\xd8\xff")
                {
                    continue;
                }
                let picture = media_library::decode_managed_image(&original.bytes)?;
                return Ok((
                    photo.title.clone(),
                    ctx.load_texture(
                        format!("portrait-{}", photo.id),
                        picture,
                        egui::TextureOptions::LINEAR,
                    ),
                ));
            }
            Err("No preserved PNG or JPEG photograph linked to this person".into())
        })());
    }

    pub(crate) fn show(
        &mut self,
        ui: &mut egui::Ui,
        app: &Application,
        person: &Person,
        events: &[Event],
        relationships: &[Relationship],
    ) -> bool {
        if self.loaded.as_ref() != Some(&person.id) {
            self.load(app, &person.id, ui.ctx());
        }
        let mut media = false;
        egui::Frame::new()
            .fill(crate::desktop_style::tone(
                ui,
                [27, 39, 52],
                [231, 239, 245],
            ))
            .stroke(egui::Stroke::new(
                1_f32,
                crate::desktop_style::tone(ui, [56, 77, 94], [174, 193, 207]),
            ))
            .corner_radius(12.0)
            .inner_margin(12)
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.vertical(|ui| {
                        if let Some(Ok((title, texture))) = &self.result {
                            ui.add(egui::Image::new(texture).max_width(112.0).max_height(130.0))
                                .on_hover_text(title);
                        } else {
                            let (rect, _) = ui
                                .allocate_exact_size(egui::vec2(100., 100.), egui::Sense::hover());
                            ui.painter()
                                .rect_filled(rect, 8.0, ui.visuals().faint_bg_color);
                            let name = person.display_name();
                            let initials: String = name
                                .split_whitespace()
                                .filter_map(|word| word.chars().next())
                                .take(2)
                                .flat_map(char::to_uppercase)
                                .collect();
                            ui.painter().text(
                                rect.center(),
                                egui::Align2::CENTER_CENTER,
                                initials,
                                egui::FontId::proportional(32.),
                                ui.visuals().text_color(),
                            );
                            if let Some(Err(message)) = &self.result {
                                ui.label(egui::RichText::new("No portrait").small())
                                    .on_hover_text(message);
                            }
                        }
                        if ui.small_button("Refresh photo").clicked() {
                            self.load(app, &person.id, ui.ctx());
                        }
                        if ui.small_button("Linked media").clicked() {
                            media = true;
                        }
                    });
                    ui.vertical(|ui| {
                        ui.label(egui::RichText::new("Vital records").size(19.0).strong());
                        for (kind, label) in [
                            (EventType::Birth, "Birth"),
                            (EventType::Baptism, "Baptism"),
                            (EventType::Marriage, "Marriage"),
                            (EventType::Death, "Death"),
                            (EventType::Burial, "Burial"),
                        ] {
                            let matches: Vec<_> =
                                events.iter().filter(|e| e.event_type == kind).collect();
                            if matches.is_empty() {
                                if matches!(kind, EventType::Birth | EventType::Death) {
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(egui::RichText::new(label).strong());
                                        ui.weak("Not recorded");
                                    });
                                }
                                continue;
                            }
                            for event in matches {
                                let date = event
                                    .date
                                    .as_ref()
                                    .map(ToString::to_string)
                                    .unwrap_or_else(|| "Undated".into());
                                let place = event
                                    .place_id
                                    .as_ref()
                                    .map(|id| match app.get_place(id) {
                                        Ok(p) => p.name,
                                        Err(e) => format!("Location error: {e}"),
                                    })
                                    .unwrap_or_default();
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(egui::RichText::new(label).strong().color(
                                        crate::desktop_style::tone(
                                            ui,
                                            [141, 200, 218],
                                            [20, 96, 126],
                                        ),
                                    ));
                                    ui.label(egui::RichText::new(date).strong());
                                    if !place.is_empty() {
                                        ui.weak(place);
                                    }
                                });
                            }
                        }
                        ui.separator();
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                egui::RichText::new(events.len().to_string())
                                    .size(20.)
                                    .strong()
                                    .color(crate::desktop_style::tone(
                                        ui,
                                        [141, 200, 218],
                                        [20, 96, 126],
                                    )),
                            );
                            ui.label("Recorded events");
                            ui.separator();
                            ui.label(
                                egui::RichText::new(relationships.len().to_string())
                                    .size(20.)
                                    .strong()
                                    .color(crate::desktop_style::tone(
                                        ui,
                                        [141, 200, 218],
                                        [20, 96, 126],
                                    )),
                            );
                            ui.label("Recorded links");
                        });
                        ui.label(
                            egui::RichText::new("Recorded dates; unknowns remain unknown.").small(),
                        );
                    });
                });
            });
        media
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn timeline_orders_known_dates_without_altering_original_precision() {
        let person = PersonId::new();
        let mut later = Event::new(EventType::Death, person.clone());
        later.date = EventDate::parse_calendar_input("1901");
        let mut early = Event::new(EventType::Birth, person.clone());
        early.date = EventDate::parse_calendar_input("1837-12");
        let unknown = Event::new(EventType::Residence, person);
        let mut events = vec![later.clone(), unknown.clone(), early.clone()];
        sort_events(&mut events);
        assert_eq!(events, vec![early, later, unknown]);
    }
}

/// A consistent, read-only source/evidence snapshot for the selected individual.
/// Links are based on explicit citations and assertions, not name matching.
#[derive(Default)]
pub(crate) struct Research {
    person: Option<PersonId>,
    snapshot: Option<Result<ResearchSnapshot, String>>,
}
struct ResearchSnapshot {
    claims: Vec<EvidenceClaim>,
    sources: Vec<(Source, usize)>,
    tasks: Vec<Task>,
    document_count: usize,
}
pub(crate) enum ResearchAction {
    Source(Source),
    Claim(EvidenceClaim),
    Documents(SourceId),
    PersonDocuments,
    Tasks,
}
impl ResearchSnapshot {
    fn load(app: &Application, person: &PersonId) -> kinforge_core::KinforgeResult<Self> {
        app.database().atomic(|| {
            let mut claims: Vec<_> = app
                .list_claims()?
                .into_iter()
                .filter(|c| &c.person_id == person)
                .collect();
            claims.sort_by_cached_key(|c| (c.field.to_lowercase(), c.id.as_str()));
            let mut source_ids: std::collections::HashSet<_> =
                claims.iter().map(|c| c.source_id.clone()).collect();
            for event in app.list_events_for_person(person)? {
                for citation in app.list_citations_for_event(&event.id)? {
                    source_ids.insert(citation.source_id);
                }
            }
            let mut sources = Vec::new();
            let mut documents: std::collections::HashSet<_> = app
                .list_media_for_person(person)?
                .into_iter()
                .map(|m| m.id)
                .collect();
            for id in source_ids {
                let source = app.get_source(&id)?;
                let media = app.list_media_for_source(&id)?;
                let count = media.len();
                documents.extend(media.into_iter().map(|m| m.id));
                sources.push((source, count));
            }
            sources.sort_by_cached_key(|(source, _)| {
                (source.title.to_lowercase(), source.id.as_str())
            });
            let tasks = app.list_tasks_for_person(person)?;
            Ok(Self {
                claims,
                sources,
                tasks,
                document_count: documents.len(),
            })
        })
    }
}
impl Research {
    pub(crate) fn invalidate(&mut self) {
        self.person = None;
        self.snapshot = None;
    }
    pub(crate) fn show(
        &mut self,
        ui: &mut egui::Ui,
        app: &Application,
        person: &PersonId,
    ) -> Option<ResearchAction> {
        if self.person.as_ref() != Some(person) {
            self.invalidate();
            self.person = Some(person.clone());
        }
        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new("Research dossier").size(21.0).strong());
            if ui.small_button("Refresh").clicked() {
                self.snapshot = None;
            }
        });
        let snapshot = self
            .snapshot
            .get_or_insert_with(|| ResearchSnapshot::load(app, person).map_err(|e| e.to_string()));
        let data = match snapshot {
            Ok(value) => value,
            Err(e) => {
                ui.colored_label(egui::Color32::RED, format!("Research unavailable: {e}"));
                return None;
            }
        };
        let mut action = None;
        let open_tasks = data
            .tasks
            .iter()
            .filter(|t| t.status != TaskStatus::Done)
            .count();
        let metrics = [
            (data.claims.len(), "Assertions"),
            (data.sources.len(), "Sources"),
            (data.document_count, "Linked media"),
            (open_tasks, "Open tasks"),
        ];
        let count = if ui.available_width() >= 560.0 {
            4
        } else if ui.available_width() >= 260.0 {
            2
        } else {
            1
        };
        for row in metrics.chunks(count) {
            ui.columns(count, |columns| {
                for (ui, (value, label)) in columns.iter_mut().zip(row) {
                    egui::Frame::new()
                        .fill(crate::desktop_style::tone(
                            ui,
                            [34, 44, 56],
                            [231, 237, 243],
                        ))
                        .corner_radius(7.0)
                        .inner_margin(10)
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.label(
                                egui::RichText::new(value.to_string())
                                    .size(26.)
                                    .strong()
                                    .color(crate::desktop_style::tone(
                                        ui,
                                        [113, 198, 220],
                                        [20, 96, 126],
                                    )),
                            );
                            ui.label(egui::RichText::new(*label).size(13.));
                        });
                }
            });
        }
        let evidence_header = egui::CollapsingHeader::new(format!(
            "Evidence and recorded assertions ({})",
            data.claims.len()
        ))
        .id_salt(("dossier-claims", person.as_str()))
        .show(ui, |ui| {
            for claim in &data.claims {
                ui.group(|ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.strong(&claim.field);
                        ui.label(format!("{}", claim.status));
                        if super::tracked_control(
                            ui.small_button("Review"),
                            &format!("dossier-claim:{}", claim.id),
                        )
                        .clicked()
                        {
                            action = Some(ResearchAction::Claim(claim.clone()));
                        }
                    });
                    ui.label(&claim.proposed_value);
                    if let Some((source, _)) =
                        data.sources.iter().find(|(s, _)| s.id == claim.source_id)
                    {
                        ui.label(egui::RichText::new(&source.title).small());
                    }
                    if let Some(locator) = &claim.locator {
                        ui.label(egui::RichText::new(locator).small());
                    }
                    if let Some(notes) = &claim.rationale {
                        ui.collapsing("Assessment reasoning", |ui| {
                            ui.label(notes);
                        });
                    }
                });
            }
            if data.claims.is_empty() {
                ui.label("No independent evidence assertions recorded.");
            }
        });
        super::tracked_control(evidence_header.header_response, "dossier-evidence");
        egui::CollapsingHeader::new(format!("Sources and documents ({})", data.sources.len()))
            .id_salt(("dossier-sources", person.as_str()))
            .show(ui, |ui| {
                if ui
                    .link("Media attached directly to this individual")
                    .clicked()
                {
                    action = Some(ResearchAction::PersonDocuments);
                }
                for (source, count) in &data.sources {
                    ui.horizontal_wrapped(|ui| {
                        if ui.link(&source.title).clicked() {
                            action = Some(ResearchAction::Source(source.clone()));
                        }
                        if *count > 0
                            && super::tracked_control(
                                ui.small_button(format!("Documents ({count})")),
                                &format!("dossier-documents:{}", source.id),
                            )
                            .clicked()
                        {
                            action = Some(ResearchAction::Documents(source.id.clone()));
                        }
                    });
                }
            });
        egui::CollapsingHeader::new(format!("Outstanding investigations ({open_tasks})"))
            .id_salt(("dossier-tasks", person.as_str()))
            .show(ui, |ui| {
                for task in data.tasks.iter().filter(|t| t.status != TaskStatus::Done) {
                    ui.label(format!("{} - {}", task.priority, task.description));
                }
                if ui.button("Manage research tasks").clicked() {
                    action = Some(ResearchAction::Tasks);
                }
            });
        action
    }
}

#[cfg(test)]
mod dossier_tests {
    use super::*;
    #[test]
    fn research_snapshot_links_only_explicit_sources_and_person_claims() {
        let app = Application::open_in_memory().unwrap();
        let a = app.add_person(Some("A"), None, Sex::Unknown, None).unwrap();
        let b = app.add_person(Some("B"), None, Sex::Unknown, None).unwrap();
        let source = app
            .add_source("Register", None, None, None, None, None)
            .unwrap();
        let other = app
            .add_source("Other", None, None, None, None, None)
            .unwrap();
        for (person, src) in [(&a.id, &source.id), (&b.id, &other.id)] {
            let mut claim = EvidenceClaim::new(person.clone(), src.clone());
            claim.field = "Birth".into();
            claim.proposed_value = "Recorded date".into();
            app.create_claim(claim).unwrap();
        }
        let snapshot = ResearchSnapshot::load(&app, &a.id).unwrap();
        assert_eq!(snapshot.claims.len(), 1);
        assert_eq!(snapshot.sources.len(), 1);
        assert_eq!(snapshot.sources[0].0.id, source.id);
        assert_eq!(snapshot.document_count, 0);
    }
}
