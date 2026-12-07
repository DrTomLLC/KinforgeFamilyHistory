use super::*;

pub(crate) fn sort_events(events: &mut [Event]) {
    events.sort_by_cached_key(|e| {
        let anchor = e
            .date
            .as_ref()
            .and_then(EventDate::search_bounds)
            .and_then(|(a, b)| a.or(b));
        (anchor.is_none(), anchor, e.id.as_str())
    });
}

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
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    if let Some(Ok((title, texture))) = &self.result {
                        ui.add(egui::Image::new(texture).max_width(112.0).max_height(130.0))
                            .on_hover_text(title);
                    } else {
                        let (rect, _) =
                            ui.allocate_exact_size(egui::vec2(100., 100.), egui::Sense::hover());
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
                    ui.label(egui::RichText::new("Vital records").strong());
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
                                ui.label(format!("{label}: not recorded"));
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
                            ui.label(format!("{label}  {date}  {place}"));
                        }
                    }
                    ui.separator();
                    ui.label(format!(
                        "{} recorded life events  |  {} explicit family connections",
                        events.len(),
                        relationships.len()
                    ));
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
