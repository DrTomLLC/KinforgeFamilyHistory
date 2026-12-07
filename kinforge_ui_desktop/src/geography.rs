use super::*;
use std::collections::HashMap;

pub(crate) struct Geography {
    selected: Option<PlaceId>,
    focus_only: bool,
    zoom: f32,
    center: egui::Vec2,
}
impl Default for Geography {
    fn default() -> Self {
        Self {
            selected: None,
            focus_only: false,
            zoom: 1.0,
            center: egui::Vec2::ZERO,
        }
    }
}
fn coastlines() -> &'static Vec<Vec<(f64, f64)>> {
    static DATA: std::sync::OnceLock<Vec<Vec<(f64, f64)>>> = std::sync::OnceLock::new();
    DATA.get_or_init(|| {
        include_str!("../assets/natural-earth-coastline.txt")
            .lines()
            .map(|line| {
                line.split_ascii_whitespace()
                    .filter_map(|pair| {
                        let (lon, lat) = pair.split_once(',')?;
                        Some((lat.parse().ok()?, lon.parse().ok()?))
                    })
                    .collect()
            })
            .collect()
    })
}

fn coordinates(place: &Place) -> Option<(f64, f64)> {
    match (place.latitude, place.longitude) {
        (Some(lat), Some(lon))
            if lat.is_finite()
                && lon.is_finite()
                && (-90.0..=90.0).contains(&lat)
                && (-180.0..=180.0).contains(&lon) =>
        {
            Some((lat, lon))
        }
        _ => None,
    }
}

fn chronologically_separated(first: &Event, second: &Event) -> bool {
    let a = first
        .date
        .as_ref()
        .and_then(EventDate::search_bounds)
        .and_then(|(_, end)| end);
    let b = second
        .date
        .as_ref()
        .and_then(EventDate::search_bounds)
        .and_then(|(start, _)| start);
    matches!((a,b),(Some(a),Some(b)) if a<b)
}

pub(crate) enum Action {
    Edit(Place),
    Person(PersonId),
    Citations(EventId),
}

impl Geography {
    pub(crate) fn focus_location(&mut self, place: &Place) {
        self.selected = Some(place.id.clone());
        self.focus_only = false;
        if let Some((lat, lon)) = coordinates(place) {
            self.center = egui::vec2(lon as f32, lat as f32);
            self.zoom = 8.0;
        }
    }
    pub(crate) fn show(
        &mut self,
        ui: &mut egui::Ui,
        app: &Application,
        focal: Option<&PersonId>,
    ) -> Option<Action> {
        ui.heading("Historical locations");
        ui.label("Offline geographic reference · Natural Earth modern generalized coastline. No historical borders or travel routes are inferred.");
        if focal.is_some() {
            ui.checkbox(&mut self.focus_only, "Limit to selected individual");
        } else {
            self.focus_only = false;
        }
        let db = app.database();
        let snapshot = db.atomic(|| {
            let places = db.list_places()?;
            let events = if self.focus_only {
                match focal {
                    Some(id) => db.list_events_for_person(id)?,
                    None => Vec::new(),
                }
            } else {
                db.list_all_events()?
            };
            Ok((places, events))
        });
        let (places, mut events) = match snapshot {
            Ok(data) => data,
            Err(e) => {
                ui.colored_label(egui::Color32::RED, e.to_string());
                return None;
            }
        };
        profile::sort_events(&mut events);
        let mut counts = HashMap::<PlaceId, usize>::new();
        for event in &events {
            if let Some(id) = &event.place_id {
                *counts.entry(id.clone()).or_default() += 1;
            }
        }
        let visible: Vec<_> = places
            .iter()
            .filter(|p| !self.focus_only || counts.contains_key(&p.id))
            .collect();
        let plotted: Vec<_> = visible
            .iter()
            .filter_map(|p| coordinates(p).map(|(lat, lon)| (*p, lat, lon)))
            .collect();
        ui.label(format!(
            "{} coordinate locations / {} locations without valid coordinates",
            plotted.len(),
            visible.len() - plotted.len()
        ));
        if self.focus_only {
            ui.label("Lines show straight connections between chronologically separated recorded events, not documented migration routes.");
        }
        ui.horizontal_wrapped(|ui| {
            ui.add(egui::Slider::new(&mut self.zoom, 1.0..=20.0).text("Map zoom"));
            if ui.button("World view").clicked() {
                self.zoom = 1.0;
                self.center = egui::Vec2::ZERO;
            }
            if ui.button("Fit recorded locations").clicked() && !plotted.is_empty() {
                let (mut min_lat, mut max_lat, mut min_lon, mut max_lon) =
                    (90_f64, -90_f64, 180_f64, -180_f64);
                for (_, lat, lon) in &plotted {
                    min_lat = min_lat.min(*lat);
                    max_lat = max_lat.max(*lat);
                    min_lon = min_lon.min(*lon);
                    max_lon = max_lon.max(*lon);
                }
                self.center = egui::vec2(
                    ((min_lon + max_lon) / 2.) as f32,
                    ((min_lat + max_lat) / 2.) as f32,
                );
                self.zoom = ((340.0 / (max_lon - min_lon).max(8.0))
                    .min(160.0 / (max_lat - min_lat).max(8.0)) as f32)
                    .clamp(1.0, 20.0);
            }
            ui.label("Drag the map to pan");
        });
        let width = ui.available_width().max(240.0);
        let (rect, drag) = ui.allocate_exact_size(egui::vec2(width, 320.0), egui::Sense::drag());
        let area = rect.shrink2(egui::vec2(28.0, 22.0));
        if drag.dragged() {
            let delta = ui.ctx().input(|i| i.pointer.delta());
            self.center.x =
                (self.center.x - delta.x / area.width() * 360.0 / self.zoom).clamp(-180.0, 180.0);
            self.center.y =
                (self.center.y + delta.y / area.height() * 180.0 / self.zoom).clamp(-90.0, 90.0);
        }
        let project = |lat: f64, lon: f64| {
            egui::pos2(
                area.center().x + (lon as f32 - self.center.x) / 360.0 * area.width() * self.zoom,
                area.center().y - (lat as f32 - self.center.y) / 180.0 * area.height() * self.zoom,
            )
        };
        let painter = ui.painter_at(area);
        painter.rect_filled(area, 4.0, ui.visuals().faint_bg_color);
        let coastline = egui::Stroke::new(1.0_f32, ui.visuals().text_color().gamma_multiply(0.65));
        for path in coastlines() {
            for points in path.windows(2) {
                if (points[0].1 - points[1].1).abs() > 180.0 {
                    continue;
                }
                painter.line_segment(
                    [
                        project(points[0].0, points[0].1),
                        project(points[1].0, points[1].1),
                    ],
                    coastline,
                );
            }
        }
        let grid = egui::Stroke::new(0.6_f32, ui.visuals().weak_text_color());
        for lat in (-90..=90).step_by(30) {
            let a = project(lat as f64, -180.);
            let b = project(lat as f64, 180.);
            painter.line_segment([a, b], grid);
            painter.text(
                a,
                egui::Align2::RIGHT_CENTER,
                format!("{lat}°"),
                egui::FontId::proportional(10.0),
                ui.visuals().text_color(),
            );
        }
        for lon in (-180..=180).step_by(60) {
            let a = project(-90., lon as f64);
            let b = project(90., lon as f64);
            painter.line_segment([a, b], grid);
            painter.text(
                a,
                egui::Align2::CENTER_TOP,
                format!("{lon}°"),
                egui::FontId::proportional(10.0),
                ui.visuals().text_color(),
            );
        }
        let positions: HashMap<_, _> = plotted
            .iter()
            .map(|(p, lat, lon)| (p.id.clone(), project(*lat, *lon)))
            .collect();
        if self.focus_only {
            for pair in events.windows(2) {
                if !chronologically_separated(&pair[0], &pair[1]) {
                    continue;
                }
                let a = pair[0].place_id.as_ref().and_then(|id| positions.get(id));
                let b = pair[1].place_id.as_ref().and_then(|id| positions.get(id));
                if let (Some(a), Some(b)) = (a, b) {
                    if (a.x - b.x).abs() < area.width() / 2.0 {
                        painter.line_segment(
                            [*a, *b],
                            egui::Stroke::new(1.5_f32, egui::Color32::from_rgb(95, 155, 210)),
                        );
                    }
                }
            }
        }
        for (place, _, _) in &plotted {
            let at = positions[&place.id];
            if !area.contains(at) {
                continue;
            }
            let hit = egui::Rect::from_center_size(at, egui::vec2(20.0, 20.0));
            let response = ui.interact(hit, ui.id().with(place.id.as_str()), egui::Sense::click());
            if response.clicked() {
                self.selected = Some(place.id.clone());
            }
            let color = if self.selected.as_ref() == Some(&place.id) {
                egui::Color32::GOLD
            } else {
                egui::Color32::from_rgb(76, 143, 205)
            };
            painter.circle_filled(at, 5.0, color);
            response.on_hover_text(format!(
                "{} — {} event(s)",
                place.name,
                counts.get(&place.id).copied().unwrap_or(0)
            ));
        }
        let mut action = None;
        if let Some(place) = self
            .selected
            .as_ref()
            .and_then(|id| visible.iter().find(|p| p.id == *id))
        {
            ui.horizontal_wrapped(|ui| {
                ui.strong(&place.name);
                if ui.button("Edit location").clicked() {
                    action = Some(Action::Edit((*place).clone()));
                }
            });
        }
        egui::ScrollArea::vertical().show(ui, |ui| {
            for place in visible {
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .selectable_label(self.selected.as_ref() == Some(&place.id), &place.name)
                        .clicked()
                    {
                        self.selected = Some(place.id.clone());
                    }
                    match coordinates(place) {
                        Some((lat, lon)) => {
                            ui.label(format!("{lat:.4}, {lon:.4}"));
                        }
                        None => {
                            ui.label("Coordinates not recorded");
                        }
                    }
                    ui.label(format!(
                        "{} event(s)",
                        counts.get(&place.id).copied().unwrap_or(0)
                    ));
                    if ui.button("Edit").clicked() {
                        action = Some(Action::Edit(place.clone()));
                    }
                });
                if self.selected.as_ref() == Some(&place.id) {
                    for e in events
                        .iter()
                        .filter(|e| e.place_id.as_ref() == Some(&place.id))
                    {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(format!(
                                "{} | {}",
                                e.date
                                    .as_ref()
                                    .map(ToString::to_string)
                                    .unwrap_or_else(|| "Undated".into()),
                                e.event_type
                            ));
                            if ui
                                .link(
                                    app.get_person(&e.person_id)
                                        .map(|p| p.display_name())
                                        .unwrap_or_else(|_| "Missing person".into()),
                                )
                                .clicked()
                            {
                                action = Some(Action::Person(e.person_id.clone()));
                            }
                            if ui.small_button("Citations").clicked() {
                                action = Some(Action::Citations(e.id.clone()));
                            }
                        });
                    }
                }
            }
        });
        action
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bundled_public_domain_coastline_has_valid_paths() {
        let paths = coastlines();
        assert_eq!(paths.len(), 134);
        assert!(paths.iter().all(|p| p.len() >= 2
            && p.iter()
                .all(|(lat, lon)| (-90.0..=90.0).contains(lat) && (-180.0..=180.0).contains(lon))));
    }
    #[test]
    fn selecting_a_recorded_location_resets_person_filter_and_centers_map() {
        let mut map = Geography::default();
        let mut place = Place::new("Historical locality");
        place.latitude = Some(48.5);
        place.longitude = Some(7.8);
        map.focus_only = true;
        map.focus_location(&place);
        assert_eq!(map.selected, Some(place.id.clone()));
        assert!(!map.focus_only);
        assert_eq!(map.center, egui::vec2(7.8, 48.5));
        assert_eq!(map.zoom, 8.0);
    }

    #[test]
    fn invalid_and_unrecorded_coordinates_are_not_plotted() {
        let mut p = Place::new("Unresolved place");
        assert_eq!(coordinates(&p), None);
        p.latitude = Some(95.0);
        p.longitude = Some(3.0);
        assert_eq!(coordinates(&p), None);
        p.latitude = Some(48.0);
        assert_eq!(coordinates(&p), Some((48.0, 3.0)));
    }
    #[test]
    fn overlapping_historical_periods_are_not_connected_as_ordered() {
        let id = PersonId::new();
        let mut a = Event::new(EventType::Residence, id.clone());
        let mut b = Event::new(EventType::Residence, id);
        a.date = EventDate::parse_calendar_input("1837");
        b.date = EventDate::parse_calendar_input("1837-12");
        assert!(!chronologically_separated(&a, &b));
        b.date = EventDate::parse_calendar_input("1838");
        assert!(chronologically_separated(&a, &b));
        b.date = None;
        assert!(!chronologically_separated(&a, &b));
    }
}
