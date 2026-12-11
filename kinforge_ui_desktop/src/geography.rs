use super::*;
use std::collections::HashMap;
const MAX_MAP_ZOOM: f32 = 1_000_000.;
fn map_geo(center: [f64; 2], zoom: f32, area: egui::Rect, p: egui::Pos2) -> [f64; 2] {
    [
        center[0]
            + (p.x - area.center().x) as f64 / area.width().max(1.) as f64 * 360. / zoom as f64,
        center[1]
            - (p.y - area.center().y) as f64 / area.height().max(1.) as f64 * 180. / zoom as f64,
    ]
}
fn map_zoom_at(center: [f64; 2], old: f32, new: f32, area: egui::Rect, p: egui::Pos2) -> [f64; 2] {
    let a = map_geo(center, old, area, p);
    let b = map_geo(center, new, area, p);
    [
        (center[0] + a[0] - b[0]).clamp(-180., 180.),
        (center[1] + a[1] - b[1]).clamp(-90., 90.),
    ]
}

/// Reserve preview text before ordinary place labels; keep it clear of recorded markers.
fn preview_label_rect(
    area: egui::Rect,
    at: egui::Pos2,
    size: egui::Vec2,
    recorded: &[egui::Pos2],
) -> Option<egui::Rect> {
    [
        at + egui::vec2(14., -size.y / 2.),
        at + egui::vec2(-size.x / 2., -size.y - 14.),
        at + egui::vec2(-size.x / 2., 14.),
        at + egui::vec2(-size.x - 14., -size.y / 2.),
    ]
    .into_iter()
    .map(|pos| egui::Rect::from_min_size(pos, size))
    .find(|rect| {
        area.contains_rect(*rect)
            && recorded.iter().all(|point| {
                !rect.intersects(egui::Rect::from_center_size(*point, egui::vec2(16., 16.)))
            })
    })
}

pub(crate) struct Geography {
    selected: Option<PlaceId>,
    assertion_preview: Option<LocalityAssertion>,
    globe_view: bool,
    controls_open: bool,
    locations_open: bool,
    globe_connections: bool,
    globe: crate::geographic_globe::Globe,
    focus_only: bool,
    zoom: f32,
    center: [f64; 2],
    earth_map: Option<egui::TextureHandle>,
    period_filter: bool,
    year_from: i32,
    year_to: i32,
    include_unresolved_dates: bool,
    modern_boundaries: bool,
    location_labels: bool,
    reference_path: Option<std::path::PathBuf>,
    references: HashMap<String, LocationReference>,
    reference_error: Option<String>,
    historical: Vec<HistoricalLine>,
    historical_error: Option<String>,
    historical_enabled: bool,
    historical_year: i32,
    rasters: crate::historical_raster::Rasters,
    modern_rasters: crate::historical_raster::Rasters,
    modern_initialized: bool,
    jurisdictions: crate::historical_jurisdiction::References,
    jurisdiction_editor: crate::historical_jurisdiction::Editor,
}
impl Default for Geography {
    fn default() -> Self {
        Self {
            selected: None,
            assertion_preview: None,
            globe_view: true,
            controls_open: false,
            locations_open: false,
            globe_connections: false,
            globe: crate::geographic_globe::Globe::default(),
            focus_only: false,
            zoom: 1.0,
            center: [0., 0.],
            earth_map: None,
            period_filter: false,
            year_from: 1700,
            year_to: 2026,
            include_unresolved_dates: true,
            modern_boundaries: false,
            location_labels: true,
            reference_path: None,
            references: HashMap::new(),
            reference_error: None,
            historical: Vec::new(),
            historical_error: None,
            historical_enabled: false,
            historical_year: 1837,
            rasters: Default::default(),
            modern_rasters: Default::default(),
            modern_initialized: false,
            jurisdictions: Default::default(),
            jurisdiction_editor: Default::default(),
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

type Lines = Vec<Vec<(f64, f64)>>;
struct HistoricalLine {
    name: String,
    from: i32,
    to: i32,
    provenance: String,
    points: Vec<(f64, f64)>,
}
fn parse_historical(text: &str) -> Result<Vec<HistoricalLine>, String> {
    let mut result = Vec::new();
    let mut vertices = 0;
    for (i, line) in text.trim_start_matches('\u{feff}').lines().enumerate() {
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        let fields: Vec<_> = line.split('\t').collect();
        let invalid = || format!("Invalid historical overlay at line {}", i + 1);
        if fields.len() != 5 || fields[0].trim().is_empty() || fields[3].trim().is_empty() {
            return Err(invalid());
        }
        let from = fields[1].parse::<i32>().map_err(|_| invalid())?;
        let to = fields[2].parse::<i32>().map_err(|_| invalid())?;
        if !(-9999..=9999).contains(&from) || !(-9999..=9999).contains(&to) || from > to {
            return Err(invalid());
        }
        let mut points = Vec::new();
        for pair in fields[4].split_ascii_whitespace() {
            let (lon, lat) = pair.split_once(',').ok_or_else(invalid)?;
            let lon = lon.parse::<f64>().map_err(|_| invalid())?;
            let lat = lat.parse::<f64>().map_err(|_| invalid())?;
            if !(-180.0..=180.0).contains(&lon) || !(-90.0..=90.0).contains(&lat) {
                return Err(invalid());
            }
            vertices += 1;
            if vertices > 20_000 {
                return Err("Historical overlay exceeds 20,000 vertices".into());
            }
            points.push((lat, lon));
        }
        if points.len() < 2 || result.len() >= 1000 {
            return Err(invalid());
        }
        result.push(HistoricalLine {
            name: fields[0].into(),
            from,
            to,
            provenance: fields[3].into(),
            points,
        });
    }
    Ok(result)
}
fn historical_at(lines: &[HistoricalLine], year: i32) -> impl Iterator<Item = &HistoricalLine> {
    lines.iter().filter(move |l| l.from <= year && year <= l.to)
}
fn parse_lines(raw: &str) -> Lines {
    raw.lines()
        .map(|line| {
            line.split_ascii_whitespace()
                .filter_map(|pair| {
                    let (lon, lat) = pair.split_once(',')?;
                    Some((lat.parse().ok()?, lon.parse().ok()?))
                })
                .collect()
        })
        .collect()
}
fn detailed_coastlines() -> &'static Lines {
    static DATA: std::sync::OnceLock<Lines> = std::sync::OnceLock::new();
    DATA.get_or_init(|| parse_lines(include_str!("../assets/coastline-50m.txt")))
}
fn modern_boundaries() -> &'static Lines {
    static DATA: std::sync::OnceLock<Lines> = std::sync::OnceLock::new();
    DATA.get_or_init(|| parse_lines(include_str!("../assets/modern-boundaries-110m.txt")))
}
fn event_in_period(event: &Event, from: i32, to: i32, unresolved: bool) -> bool {
    if from > to {
        return false;
    }
    match &event.date {
        Some(date) if date.search_bounds().is_some() => date.overlaps_years(Some(from), Some(to)),
        _ => unresolved,
    }
}
fn draw_lines(
    painter: &egui::Painter,
    area: egui::Rect,
    lines: &Lines,
    project: &impl Fn(f64, f64) -> egui::Pos2,
    stroke: egui::Stroke,
) {
    for path in lines {
        let mut previous: Option<(f64, egui::Pos2)> = None;
        for &(lat, lon) in path {
            let at = project(lat, lon);
            if let Some((old_lon, prior)) = previous {
                if (lon - old_lon).abs() <= 180.0
                    && egui::Rect::from_two_pos(prior, at).intersects(area)
                {
                    painter.line_segment([prior, at], stroke);
                }
            }
            previous = Some((lon, at));
        }
    }
}
struct LocationReference {
    name: String,
    lat: f64,
    lon: f64,
    provenance: String,
}
fn parse_references(text: &str) -> Result<HashMap<String, LocationReference>, String> {
    let mut result = HashMap::new();
    for (index, line) in text.trim_start_matches('\u{feff}').lines().enumerate() {
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        let fields: Vec<_> = line.split('\t').collect();
        if fields.len() != 5
            || fields[0].is_empty()
            || fields[1].is_empty()
            || fields[4].trim().is_empty()
        {
            return Err(format!("Invalid location reference at line {}", index + 1));
        }
        let lat = fields[2]
            .parse::<f64>()
            .map_err(|_| "Invalid reference latitude")?;
        let lon = fields[3]
            .parse::<f64>()
            .map_err(|_| "Invalid reference longitude")?;
        if !(-90.0..=90.0).contains(&lat) || !(-180.0..=180.0).contains(&lon) {
            return Err("Reference coordinates out of range".into());
        }
        if result
            .insert(
                fields[0].into(),
                LocationReference {
                    name: fields[1].into(),
                    lat,
                    lon,
                    provenance: fields[4].into(),
                },
            )
            .is_some()
        {
            return Err("Duplicate location reference identifier".into());
        }
    }
    Ok(result)
}
fn reference_for<'a>(
    references: &'a HashMap<String, LocationReference>,
    place: &Place,
) -> Option<&'a LocationReference> {
    if place.latitude.is_some() || place.longitude.is_some() {
        return None;
    }
    references
        .get(&place.id.as_str())
        .filter(|r| r.name == place.name)
}
fn display_coordinates(
    references: &HashMap<String, LocationReference>,
    place: &Place,
) -> Option<(f64, f64)> {
    coordinates(place).or_else(|| reference_for(references, place).map(|r| (r.lat, r.lon)))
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

fn ordered_location_pairs(events: &[Event]) -> impl Iterator<Item = (&Event, &Event)> {
    events.windows(2).filter_map(|pair| {
        let (a, b) = (&pair[0], &pair[1]);
        if a.person_id == b.person_id
            && chronologically_separated(a, b)
            && matches!((&a.place_id,&b.place_id),(Some(x),Some(y)) if x!=y)
        {
            Some((a, b))
        } else {
            None
        }
    })
}
pub(crate) enum Action {
    Edit(Place),
    Person(PersonId),
    Citations(EventId),
}

impl Geography {
    pub(super) fn has_jurisdiction_draft(&self) -> bool {
        self.jurisdiction_editor.has_draft()
    }

    #[cfg(test)]
    pub(crate) fn panel_visibility(&self) -> (bool, bool) {
        (self.controls_open, self.locations_open)
    }
    #[cfg(test)]
    pub(crate) fn previewed_assertion(&self) -> Option<&LocalityAssertion> {
        self.assertion_preview.as_ref()
    }

    #[cfg(feature = "native-qa")]
    #[allow(dead_code)] // shared by the standalone globe example
    pub(crate) fn qa_panels(&mut self, controls: bool, locations: bool) {
        self.controls_open = controls;
        self.locations_open = locations;
    }
    #[cfg(feature = "native-qa")]
    #[allow(dead_code)]
    pub(crate) fn qa_flight(&mut self) {
        self.qa_local(true, 48.5, 7.8, 100.);
        self.globe.fly_to(40.8098, -74.1869, 32768.);
    }
    #[cfg(feature = "native-qa")]
    #[allow(dead_code)]
    pub(crate) fn qa_flight_arrived(&self) -> bool {
        self.globe.qa_arrived(40.8098, -74.1869, 32768.)
    }
    pub(crate) fn open_globe(&mut self) {
        self.globe_view = true;
    }
    #[cfg(feature = "native-qa")]
    pub(crate) fn qa_local(&mut self, globe: bool, lat: f64, lon: f64, zoom: f32) {
        self.globe_view = globe;
        self.center = [lon, lat];
        self.zoom = zoom.clamp(1., MAX_MAP_ZOOM);
        self.globe.focus(lat, lon);
        self.globe.magnify(zoom);
    }
    fn preview_coordinate_assertion(&mut self, assertion: LocalityAssertion) {
        let LocalityValue::Coordinates {
            latitude,
            longitude,
            ..
        } = assertion.value
        else {
            return;
        };
        self.assertion_preview = Some(assertion);
        self.globe_view = false;
        self.center = [longitude, latitude];
        self.zoom = 8.0;
        // The map is the result of this action, not the floating evidence window.
        self.locations_open = false;
    }

    #[cfg(feature = "native-qa")]
    #[allow(dead_code)] // shared by the standalone geographic example
    pub(crate) fn qa_assertion_preview(&mut self, place: &Place, assertion: LocalityAssertion) {
        assert_eq!(place.id, assertion.place_id);
        self.focus_location(place);
        self.preview_coordinate_assertion(assertion);
    }
    pub(crate) fn open_map(&mut self) {
        self.globe_view = false;
    }
    pub(crate) fn configure_references(&mut self, path: std::path::PathBuf) {
        if self.reference_path.as_ref() == Some(&path) {
            return;
        }
        self.rasters.configure(&path);
        self.modern_rasters.configure_modern(&path);
        self.modern_initialized = false;
        self.jurisdictions.configure(&path);
        self.reference_path = Some(path);
        self.reload_references();
        self.reload_historical();
    }
    fn reload_historical(&mut self) {
        self.historical.clear();
        self.historical_error = None;
        let Some(path) = self
            .reference_path
            .as_ref()
            .map(|p| p.with_file_name("historical-overlays.tsv"))
        else {
            return;
        };
        let result = (|| -> Result<_, String> {
            use std::io::Read;
            let file = match std::fs::File::open(path) {
                Ok(f) => f,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
                Err(e) => return Err(e.to_string()),
            };
            let mut text = String::new();
            file.take(1_048_577)
                .read_to_string(&mut text)
                .map_err(|e| e.to_string())?;
            if text.len() > 1_048_576 {
                return Err("Historical overlay exceeds 1 MiB".into());
            }
            parse_historical(&text)
        })();
        match result {
            Ok(lines) => self.historical = lines,
            Err(e) => self.historical_error = Some(e),
        }
    }
    fn reload_references(&mut self) {
        self.references.clear();
        self.reference_error = None;
        let Some(path) = self.reference_path.as_ref() else {
            return;
        };
        let result = (|| -> Result<_, String> {
            use std::io::Read;
            let file = match std::fs::File::open(path) {
                Ok(f) => f,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(HashMap::new()),
                Err(e) => return Err(e.to_string()),
            };
            let mut text = String::new();
            file.take(65537)
                .read_to_string(&mut text)
                .map_err(|e| e.to_string())?;
            if text.len() > 65536 {
                return Err("Location reference file exceeds 64 KiB".into());
            }
            parse_references(&text)
        })();
        match result {
            Ok(values) => self.references = values,
            Err(e) => self.reference_error = Some(e),
        }
    }
    pub(crate) fn focus_location(&mut self, place: &Place) {
        self.assertion_preview = None;
        self.selected = Some(place.id.clone());
        self.focus_only = false;
        self.period_filter = false;
        if let Some((lat, lon)) = display_coordinates(&self.references, place) {
            self.center = [lon, lat];
            self.zoom = 8.0;
            self.globe.fly_to(lat, lon, 1.);
        }
    }
    pub(crate) fn show(
        &mut self,
        ui: &mut egui::Ui,
        app: &Application,
        focal: Option<&PersonId>,
    ) -> Option<Action> {
        ui.horizontal_wrapped(|ui| {
            ui.strong("Geographic studio");
            ui.selectable_value(&mut self.globe_view, true, "3D World Globe");
            ui.selectable_value(&mut self.globe_view, false, "Map");
            if crate::tracked_control(
                ui.selectable_label(self.controls_open, "Layers & filters"),
                "geo:controls",
            )
            .clicked()
            {
                self.controls_open = !self.controls_open;
            }
            if crate::tracked_control(
                ui.selectable_label(self.locations_open, "Locations & evidence"),
                "geo:locations",
            )
            .clicked()
            {
                self.locations_open = !self.locations_open;
            }
        });
        if focal.is_none() {
            self.focus_only = false;
        }
        if !self.modern_initialized {
            self.modern_rasters.select_first_modern(ui.ctx());
            self.modern_initialized = true;
        }
        let db = app.database();
        let snapshot = db.atomic(|| {
            let places = db.list_places()?;
            let events = db.list_all_events()?;
            Ok((places, events))
        });
        let (places, mut events) = match snapshot {
            Ok(data) => data,
            Err(e) => {
                ui.colored_label(egui::Color32::RED, e.to_string());
                return None;
            }
        };
        if self.controls_open {
            let mut open = self.controls_open;
            egui::Window::new("Geographic layers & filters")
                .id(egui::Id::new("geography_controls"))
                .open(&mut open).default_width(440.).max_height(440.).vscroll(true)
                .show(ui.ctx(),|ui|{
        ui.collapsing("Reference sources and coordinate accuracy", |ui| {
        ui.label("Offline geographic reference · Natural Earth modern generalized coastline. No historical borders or travel routes are inferred.");
        ui.horizontal_wrapped(|ui|{
            if ui.small_button("Reload location references").clicked(){self.reload_references();}
            if !self.references.is_empty(){ui.label("Settlement references are approximate, source-linked and not saved as event coordinates.");}
        });
        if let Some(error) = &self.reference_error {
            ui.colored_label(egui::Color32::RED, format!("Location references: {error}"));
        }
        });
        if focal.is_some() {
            ui.checkbox(&mut self.focus_only, "Limit to selected individual");
        } else {
            self.focus_only = false;
        }
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut self.period_filter, "Filter historical period");
            if self.period_filter {
                ui.label("From");
                ui.add(egui::DragValue::new(&mut self.year_from).range(-9999..=9999));
                ui.label("To");
                ui.add(egui::DragValue::new(&mut self.year_to).range(-9999..=9999));
                ui.checkbox(
                    &mut self.include_unresolved_dates,
                    "Include unresolved dates",
                );
            }
            ui.checkbox(&mut self.modern_boundaries, "Modern borders (reference)");
            ui.checkbox(&mut self.location_labels, "Location labels");
        });
        if self.period_filter {
            // Scrub through a period without replacing the original recorded dates.
            let (min_year, max_year) = events
                .iter()
                .filter_map(|event| event.date.as_ref().and_then(EventDate::search_bounds))
                .fold(
                    (
                        self.year_from.min(self.year_to),
                        self.year_from.max(self.year_to),
                    ),
                    |(lo, hi), (a, b)| {
                        (
                            lo.min(a.map(|d| d.year()).unwrap_or(lo)),
                            hi.max(b.map(|d| d.year()).unwrap_or(hi)),
                        )
                    },
                );
            if min_year < max_year {
                ui.add(
                    egui::Slider::new(&mut self.year_to, min_year..=max_year).text("Through year"),
                );
            }
            if self.year_from > self.year_to {
                ui.colored_label(egui::Color32::RED, "Start year must not exceed end year.");
            }

            ui.label("Period filtering uses recorded date bounds, not fabricated exact dates.");
        }

        let mut modern_year = 0;
        if let Some((center, zoom)) =
            self.modern_rasters
                .controls(ui, &mut modern_year, self.globe_view)
        {
            self.center = [center.x as f64, center.y as f64];
            self.globe.fly_to(center.y as f64,center.x as f64,zoom*0.4);
            self.zoom = zoom;
        }
        ui.collapsing("Historical layers and jurisdiction references", |ui| {
            egui::ScrollArea::vertical().id_salt("historical_layer_controls").max_height(125.).show(ui,|ui|{
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut self.historical_enabled, "Sourced historical overlays");
            if ui.small_button("Reload historical overlays").clicked() {
                self.reload_historical();
            }
            {
                ui.add(
                    egui::DragValue::new(&mut self.historical_year)
                        .range(-9999..=9999)
                        .prefix("Map year "),
                );
            }
        });
        if let Some(e) = &self.historical_error {
            ui.colored_label(egui::Color32::LIGHT_RED, e);
        }
        let active: Vec<_> = if self.historical_enabled {
            historical_at(&self.historical, self.historical_year).collect()
        } else {
            Vec::new()
        };

        if self.historical_enabled {
            ui.collapsing(format!("Historical overlay provenance ({} paths)",active.len()),|ui|{
                if active.is_empty(){ui.label("No sourced overlay for this year. Supply historical-overlays.tsv beside location-references.tsv; no historical boundaries are inferred.");}
                for l in &active {ui.add(egui::Label::new(format!("{} | {} to {} | {}",l.name,l.from,l.to,l.provenance)).wrap());}
                ui.small("Gold lines: supplied historical geometry. Modern reference borders are separate. Map year is independent of the event filter; this is not a claim about travel.");
            });
        }
        if let Some((center, zoom)) =
            self.rasters
                .controls(ui, &mut self.historical_year, self.globe_view)
        {
            self.center = [center.x as f64,center.y as f64];
            self.globe_view = false;
            self.zoom = zoom;
        }
        self.jurisdictions.controls(ui);
            });
        });
            ui.add_enabled(self.focus_only,egui::Checkbox::new(&mut self.globe_connections,"Connect ordered locations"));
            if self.globe_connections && self.focus_only {
                ui.small("Dashed great-circle references connect recorded events, not documented journeys.");
            }
            });
            self.controls_open = open;
        }
        if self.focus_only {
            events.retain(|event| Some(&event.person_id) == focal);
        }
        if self.period_filter {
            events.retain(|event| {
                event_in_period(
                    event,
                    self.year_from,
                    self.year_to,
                    self.include_unresolved_dates,
                )
            });
        }
        let historical_paths: Lines = if self.historical_enabled {
            historical_at(&self.historical, self.historical_year)
                .map(|l| l.points.clone())
                .collect()
        } else {
            Vec::new()
        };
        crate::event_order::sort_events(&mut events);
        let mut counts = HashMap::<PlaceId, usize>::new();
        for event in &events {
            if let Some(id) = &event.place_id {
                *counts.entry(id.clone()).or_default() += 1;
            }
        }
        let visible: Vec<_> = places
            .iter()
            .filter(|p| !(self.focus_only || self.period_filter) || counts.contains_key(&p.id))
            .collect();
        // A preview is a transient assertion, never a substitute for an event's
        // recorded location. Discard it if the assertion or selection changes.
        if let Some(record) = &self.assertion_preview {
            let valid = self.selected.as_ref() == Some(&record.place_id)
                && visible.iter().any(|p| p.id == record.place_id)
                && app
                    .database()
                    .list_locality_assertions_for_place(&record.place_id)
                    .is_ok_and(|records| records.contains(record));
            if !valid {
                self.assertion_preview = None;
            }
        }
        let plotted: Vec<_> = visible
            .iter()
            .filter_map(|p| {
                display_coordinates(&self.references, p).map(|(lat, lon)| (*p, lat, lon))
            })
            .collect();
        ui.label(format!(
            "{} coordinate locations / {} locations without valid coordinates",
            plotted.len(),
            visible.len() - plotted.len()
        ));
        if let Some(record) = &self.assertion_preview {
            let description = record.description();
            if ui
                .horizontal_wrapped(|ui| {
                    ui.label(format!(
                        "Source assertion preview ? {description}; recorded location unchanged."
                    ));
                    crate::tracked_control(ui.button("Clear preview"), "geo:clear-preview")
                        .clicked()
                })
                .inner
            {
                self.assertion_preview = None;
            }
        }
        let mut action = None;
        let previous_selection = self.selected.clone();
        let mut location_bounds = ui.available_rect_before_wrap();
        if self.globe_view {
            let coordinate_index: HashMap<_, _> = plotted
                .iter()
                .map(|(p, lat, lon)| (&p.id, (*lat, *lon)))
                .collect();
            let ordered: Vec<_> = if self.globe_connections && self.focus_only {
                ordered_location_pairs(&events)
                    .filter_map(|(a, b)| {
                        Some((
                            a,
                            b,
                            (
                                *coordinate_index.get(a.place_id.as_ref()?)?,
                                *coordinate_index.get(b.place_id.as_ref()?)?,
                            ),
                        ))
                    })
                    .collect()
            } else {
                Vec::new()
            };
            let connections: Vec<_> = ordered.iter().map(|(_, _, c)| *c).collect();
            self.globe.show(
                ui,
                crate::geographic_globe::Scene {
                    locations: &plotted,
                    counts: &counts,
                    labels: self.location_labels,
                    coast: coastlines(),
                    borders: self.modern_boundaries.then(modern_boundaries),
                    historical: &historical_paths,
                    rasters: &self.rasters,
                    modern_rasters: Some(&self.modern_rasters),
                    historical_year: self.historical_year,
                    connections: &connections,
                },
                &mut self.selected,
            );
            if self.locations_open && self.focus_only && self.globe_connections {
                egui::Window::new(format!("Chronological evidence links ({})",ordered.len())).id(egui::Id::new("geo_chronological_links")).default_width(400.).max_height(280.).vscroll(true).show(ui.ctx(),|ui|{
                    if ordered.is_empty(){ui.label("No strictly ordered, distinct coordinate locations in this period.");}
                    for (a,b,_) in &ordered{
                        ui.horizontal_wrapped(|ui|{
                            for (label,event) in [("Earlier",*a),("Later",*b)]{
                                let place=places.iter().find(|p|Some(&p.id)==event.place_id.as_ref()).map(|p|p.name.as_str()).unwrap_or("Unresolved location");
                                ui.label(format!("{label}: {} | {} | {place}",event.date.as_ref().map(ToString::to_string).unwrap_or_default(),event.event_type));
                                if ui.small_button("Citations").clicked(){action=Some(Action::Citations(event.id.clone()));}
                            }
                        });
                    }
                });
            }
        } else {
            if self.focus_only {
                ui.label("Lines show straight connections between chronologically separated recorded events, not documented migration routes.");
            }
            ui.horizontal_wrapped(|ui| {
                ui.add(
                    egui::Slider::new(&mut self.zoom, 1.0..=MAX_MAP_ZOOM)
                        .logarithmic(true)
                        .text("Map zoom"),
                );
                if ui.button("World view").clicked() {
                    self.zoom = 1.0;
                    self.center = [0., 0.];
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
                    self.center = [(min_lon + max_lon) / 2., (min_lat + max_lat) / 2.];
                    self.zoom = ((340.0 / (max_lon - min_lon).max(0.1))
                        .min(160.0 / (max_lat - min_lat).max(0.1))
                        as f32)
                        .clamp(1.0, MAX_MAP_ZOOM);
                }
                if ui.button("Zoom to selected place").clicked() {
                    if let Some((_, lat, lon)) = plotted
                        .iter()
                        .find(|(p, _, _)| self.selected.as_ref() == Some(&p.id))
                    {
                        self.center = [*lon, *lat];
                        self.zoom = 4096.0;
                    }
                }
                ui.small("Drag to pan | wheel to zoom at pointer");
            });
            location_bounds = ui.available_rect_before_wrap();
            let width = ui.available_width().max(240.0);
            let (rect, drag) = ui.allocate_exact_size(
                egui::vec2(
                    width,
                    crate::geographic_globe::viewport_height(ui.available_height()),
                ),
                egui::Sense::drag(),
            );
            let area = rect.shrink2(egui::vec2(2., 2.));
            if drag.dragged() {
                let delta = ui.ctx().input(|i| i.pointer.delta());
                self.center = map_geo(self.center, self.zoom, area, area.center() - delta);
                self.center[0] = self.center[0].clamp(-180., 180.);
                self.center[1] = self.center[1].clamp(-90., 90.);
            }
            if drag.hovered() {
                let (delta, p) = ui.input(|i| (i.smooth_scroll_delta.y, i.pointer.hover_pos()));
                if let Some(p) = p.filter(|p| area.contains(*p)) {
                    let new = (self.zoom * (delta * 0.002).exp()).clamp(1., MAX_MAP_ZOOM);
                    self.center = map_zoom_at(self.center, self.zoom, new, area, p);
                    self.zoom = new;
                }
            }
            let project = |lat: f64, lon: f64| {
                egui::pos2(
                    area.center().x
                        + ((lon - self.center[0]) / 360. * area.width() as f64 * self.zoom as f64)
                            as f32,
                    area.center().y
                        - ((lat - self.center[1]) / 180. * area.height() as f64 * self.zoom as f64)
                            as f32,
                )
            };
            let painter = ui.painter_at(area);
            painter.rect_filled(area, 4., egui::Color32::from_rgb(11, 22, 34));
            let texture = self.earth_map.get_or_insert_with(|| {
                let im = image::load_from_memory(include_bytes!("../assets/earth-blue-marble.jpg"))
                    .expect("embedded Earth image")
                    .to_rgba8();
                let im =
                    image::imageops::resize(&im, 2700, 1350, image::imageops::FilterType::Triangle);
                ui.ctx().load_texture(
                    "modern-earth-reference",
                    egui::ColorImage::from_rgba_unmultiplied([2700, 1350], im.as_raw()),
                    egui::TextureOptions::LINEAR,
                )
            });
            let world = egui::Rect::from_min_max(project(90., -180.), project(-90., 180.));
            let visible = world.intersect(area);
            if visible.is_positive() {
                let tl = map_geo(self.center, self.zoom, area, visible.min);
                let br = map_geo(self.center, self.zoom, area, visible.max);
                let uv = egui::Rect::from_min_max(
                    egui::pos2(
                        ((tl[0] + 180.) / 360.) as f32,
                        ((90. - tl[1]) / 180.) as f32,
                    ),
                    egui::pos2(
                        ((br[0] + 180.) / 360.) as f32,
                        ((90. - br[1]) / 180.) as f32,
                    ),
                );
                painter.image(texture.id(), visible, uv, egui::Color32::WHITE);
            }
            self.modern_rasters.draw(&painter, 0, &project);
            self.rasters.draw(&painter, self.historical_year, &project);
            let coastline = egui::Stroke::new(
                0.7_f32,
                egui::Color32::from_rgba_unmultiplied(204, 220, 224, 95),
            );
            draw_lines(
                &painter,
                area,
                if self.zoom >= 3.0 {
                    detailed_coastlines()
                } else {
                    coastlines()
                },
                &project,
                coastline,
            );
            if self.modern_boundaries {
                draw_lines(
                    &painter,
                    area,
                    modern_boundaries(),
                    &project,
                    egui::Stroke::new(0.75_f32, egui::Color32::from_rgb(156, 130, 95)),
                );
            }
            draw_lines(
                &painter,
                area,
                &historical_paths,
                &project,
                egui::Stroke::new(1.6_f32, egui::Color32::from_rgb(242, 192, 103)),
            );
            let km = 40075.0 * self.center[1].to_radians().cos().abs() / self.zoom as f64;
            let span = if km >= 1. {
                format!("{km:.1} km across")
            } else {
                format!("{:.0} m across", km * 1000.)
            };
            let status = if self
                .modern_rasters
                .coverage_at(self.center[1], self.center[0])
            {
                "Regional aerial reference (modern)"
            } else if self.zoom > 20. {
                "NASA global reference: enlarged, not street imagery"
            } else {
                "NASA Blue Marble: modern reference"
            };
            let caption = format!("{status} | {span}");
            let galley = painter.layout_no_wrap(
                caption,
                egui::FontId::proportional(11.),
                egui::Color32::WHITE,
            );
            let at = area.left_bottom() + egui::vec2(8., -galley.size().y - 8.);
            painter.rect_filled(
                egui::Rect::from_min_size(
                    at - egui::vec2(4., 3.),
                    galley.size() + egui::vec2(8., 6.),
                ),
                4.,
                egui::Color32::from_black_alpha(185),
            );
            painter.galley(at, galley, egui::Color32::WHITE);
            let grid = egui::Stroke::new(0.6_f32, egui::Color32::from_white_alpha(55));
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
            let mut label_rects: Vec<egui::Rect> = Vec::new();
            let preview = self.assertion_preview.as_ref().and_then(|record| {
                if self.selected.as_ref() != Some(&record.place_id) {
                    return None;
                }
                let LocalityValue::Coordinates {
                    latitude,
                    longitude,
                    ..
                } = record.value
                else {
                    return None;
                };
                let at = project(latitude, longitude);
                if !area.contains(at) {
                    return None;
                }
                let color = egui::Color32::from_rgb(255, 196, 100);
                let galley = painter.layout_no_wrap(
                    "Source assertion (preview)".into(),
                    egui::FontId::proportional(12.0),
                    color,
                );
                let recorded: Vec<_> = positions.values().copied().collect();
                let label =
                    preview_label_rect(area, at, galley.size() + egui::vec2(8., 4.), &recorded);
                label_rects.push(egui::Rect::from_center_size(at, egui::vec2(24., 24.)));
                if let Some(rect) = label {
                    label_rects.push(rect);
                }
                Some((at, color, galley, label))
            });
            for (place, _, _) in &plotted {
                let at = positions[&place.id];
                if !area.contains(at) {
                    continue;
                }
                let hit = egui::Rect::from_center_size(at, egui::vec2(20.0, 20.0));
                let response =
                    ui.interact(hit, ui.id().with(place.id.as_str()), egui::Sense::click());
                if response.clicked() {
                    self.selected = Some(place.id.clone());
                }
                let color = if self.selected.as_ref() == Some(&place.id) {
                    egui::Color32::GOLD
                } else {
                    egui::Color32::from_rgb(76, 143, 205)
                };
                painter.circle_filled(at, 5.0, color);
                if self.location_labels {
                    let galley = painter.layout_no_wrap(
                        place.name.clone(),
                        egui::FontId::proportional(11.0),
                        ui.visuals().text_color(),
                    );
                    let pos = at + egui::vec2(8.0, -galley.size().y / 2.0);
                    let label = egui::Rect::from_min_size(pos, galley.size()).expand(2.0);
                    if area.contains_rect(label) && !label_rects.iter().any(|r| r.intersects(label))
                    {
                        painter.rect_filled(
                            label,
                            2.0,
                            ui.visuals().panel_fill.gamma_multiply(0.9),
                        );
                        painter.galley(pos, galley, ui.visuals().text_color());
                        label_rects.push(label);
                    }
                }
                response.on_hover_text(format!(
                    "{} — {} event(s)",
                    place.name,
                    counts.get(&place.id).copied().unwrap_or(0)
                ));
            }
            if let Some((at, color, galley, label)) = preview {
                painter.circle_stroke(at, 10.0, egui::Stroke::new(2.0_f32, color));
                if let Some(label) = label {
                    painter.rect_filled(label, 3.0, egui::Color32::from_rgb(25, 32, 42));
                    painter.galley(label.min + egui::vec2(4., 2.), galley, color);
                }
            }
        }
        if self.selected != previous_selection && self.selected.is_some() {
            self.locations_open = true;
        }
        if self.locations_open {
            let mut open = self.locations_open;
            egui::Window::new("Locations & evidence")
                .id(egui::Id::new("geo_location_details"))
                .default_pos(location_bounds.min + egui::vec2(12., 12.))
                .constrain_to(location_bounds)
                .open(&mut open)
                .default_width((location_bounds.width() - 24.).clamp(220., 440.))
                .max_height((location_bounds.height() - 52.).clamp(100., 420.))
                .vscroll(true)
                .show(ui.ctx(), |ui| {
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
                    ui.vertical(|ui| {
                        for place in visible {
                            ui.horizontal_wrapped(|ui| {
                                if ui
                                    .selectable_label(
                                        self.selected.as_ref() == Some(&place.id),
                                        &place.name,
                                    )
                                    .clicked()
                                {
                                    self.selected = Some(place.id.clone());
                                }
                                match display_coordinates(&self.references, place) {
                                    Some((lat, lon)) => {
                                        ui.label(format!("{lat:.4}, {lon:.4}"));
                                        if let Some(reference) =
                                            reference_for(&self.references, place)
                                        {
                                            ui.label("Settlement reference")
                                                .on_hover_text(&reference.provenance);
                                        }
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
                                self.jurisdictions.show(ui, place, self.historical_year);
                                let section = ui.collapsing("Sourced locality assertions", |ui| {
                                    match app.database().list_locality_assertions_for_place(&place.id) {
                                        Ok(records) => for record in records {
                                            ui.group(|ui| {
                                                ui.label(record.description());
                                                ui.label(record.recorded_period());
                                                ui.label(format!("Source: {}",record.provenance));
                                                if let Some(notes)=&record.notes {ui.label(notes);}
                                                if matches!(record.value, LocalityValue::Coordinates { .. })
                                                    && crate::tracked_control(ui.button("Preview assertion on map (no record changes)"), &format!("geo:preview:{}", record.id)).clicked() {
                                                        self.preview_coordinate_assertion(record.clone());
                                                }
                                            });
                                        },
                                        Err(e) => {ui.colored_label(egui::Color32::LIGHT_RED,e.to_string());}
                                    }
                                    if self.assertion_preview.is_some() && ui.button("Clear assertion preview").clicked() {
                                        self.assertion_preview=None;
                                    }
                                });
                                crate::tracked_control(section.header_response, "geo:assertions");
                                let saved = match app
                                    .database()
                                    .list_jurisdictions_for_place(&place.id)
                                {
                                    Ok(records) => records,
                                    Err(e) => {
                                        ui.colored_label(egui::Color32::LIGHT_RED, e.to_string());
                                        Vec::new()
                                    }
                                };
                                self.jurisdiction_editor.show(
                                    ui,
                                    app,
                                    place,
                                    &saved,
                                    super::tracked_control,
                                );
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
                                    crate::historical_jurisdiction::show_event_candidates(
                                        ui, e, &saved,
                                    );
                                }
                            }
                        }
                    });
                });
            self.locations_open = open && self.locations_open;
        }
        action
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn assertion_label_avoids_recorded_markers_and_canvas_edges() {
        let area = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(300., 200.));
        let at = egui::pos2(150., 100.);
        let size = egui::vec2(120., 20.);
        let marker = egui::pos2(180., 100.);
        let label = super::preview_label_rect(area, at, size, &[marker]).unwrap();
        assert!(area.contains_rect(label));
        assert!(!label.intersects(egui::Rect::from_center_size(marker, egui::vec2(16., 16.))));
        assert!(label.max.y < at.y);
        let edge = super::preview_label_rect(area, egui::pos2(295., 100.), size, &[]).unwrap();
        assert!(area.contains_rect(edge));
        let too_small = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(50., 50.));
        assert!(super::preview_label_rect(too_small, egui::pos2(25., 25.), size, &[]).is_none());
    }

    #[test]
    fn historical_overlay_requires_provenance_dates_and_valid_coordinates() {
        let lines=super::parse_historical("Example boundary\t1800\t1820\tSynthetic test source\t10,20 11,21\nLater boundary\t1821\t1840\tSynthetic test source\t12,22 13,23").unwrap();
        assert_eq!(lines[0].points, vec![(20., 10.), (21., 11.)]);
        assert_eq!(super::historical_at(&lines, 1800).count(), 1);
        assert_eq!(
            super::historical_at(&lines, 1820).next().unwrap().name,
            "Example boundary"
        );
        assert_eq!(
            super::historical_at(&lines, 1821).next().unwrap().name,
            "Later boundary"
        );
        assert_eq!(super::historical_at(&lines, 1841).count(), 0);
        for bad in [
            "Bad\t1800\t1820\t\t10,20 11,21",
            "Bad\t1820\t1800\tSource\t10,20 11,21",
            "Bad\t1800\t1820\tSource\t181,20 11,21",
            "Bad\t1800\t1820\tSource\t10,NaN 11,21",
            "Bad\t1800\t1820\tSource\t10,20",
            "Bad\t1800\t1820\tSource\t10,20 broken",
        ] {
            assert!(super::parse_historical(bad).is_err(), "{bad}");
        }
        assert!(super::parse_historical(&format!(
            "Bad\t1800\t1820\tSource\t{}",
            "10,20 ".repeat(20_001)
        ))
        .is_err());
    }
    use super::*;
    #[test]
    fn settlement_reference_requires_exact_place_and_never_overrides_stored_coordinates() {
        let mut p = Place::new("Recorded place");
        let row = format!("{}\t{}\t48.5\t7.9\tGazetteer reference", p.id, p.name);
        let refs = parse_references(&row).unwrap();
        assert_eq!(display_coordinates(&refs, &p), Some((48.5, 7.9)));
        assert!(p.latitude.is_none());
        p.name = "Different place".into();
        assert_eq!(display_coordinates(&refs, &p), None);
        p.name = "Recorded place".into();
        p.latitude = Some(49.0);
        p.longitude = Some(8.0);
        assert_eq!(display_coordinates(&refs, &p), Some((49.0, 8.0)));
        assert!(parse_references("x\tplace\t91\t8\tsource").is_err());
    }
    #[test]
    fn detailed_reference_assets_preserve_pinned_geometry() {
        for (lines, n) in [(detailed_coastlines(), 1429), (modern_boundaries(), 333)] {
            assert_eq!(lines.len(), n);
            assert!(lines.iter().all(|line| line.len() >= 2
                && line.iter().all(
                    |(lat, lon)| (-90.0..=90.0).contains(lat) && (-180.0..=180.0).contains(lon)
                )));
        }
    }
    #[test]
    fn historical_filter_uses_bounds_and_explicit_unresolved_policy() {
        let mut event = Event::new(EventType::Birth, PersonId::new());
        event.date = EventDate::parse_calendar_input("1837-12");
        assert!(event_in_period(&event, 1837, 1837, false));
        assert!(!event_in_period(&event, 1838, 1900, true));
        event.date = None;
        assert!(!event_in_period(&event, 1800, 1900, false));
        assert!(event_in_period(&event, 1800, 1900, true));
        assert!(!event_in_period(&event, 1900, 1800, true));
    }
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
        assert_eq!(map.center, [7.8, 48.5]);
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
    fn ordered_connections_exclude_other_people_missing_places_and_uncertain_order() {
        let id = PersonId::new();
        let mut a = Event::new(EventType::Residence, id.clone());
        let mut b = Event::new(EventType::Residence, id.clone());
        a.date = EventDate::parse_calendar_input("1837");
        b.date = EventDate::parse_calendar_input("1838");
        a.place_id = Some(PlaceId::new());
        b.place_id = Some(PlaceId::new());
        assert_eq!(ordered_location_pairs(&[a.clone(), b.clone()]).count(), 1);
        b.person_id = PersonId::new();
        assert_eq!(ordered_location_pairs(&[a.clone(), b.clone()]).count(), 0);
        b.person_id = id;
        b.place_id = None;
        assert_eq!(ordered_location_pairs(&[a.clone(), b.clone()]).count(), 0);
        b.place_id = Some(PlaceId::new());
        b.date = EventDate::parse_calendar_input("1837-12");
        assert_eq!(ordered_location_pairs(&[a, b]).count(), 0);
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

#[cfg(test)]
#[test]
fn deep_map_zoom_preserves_pointer_coordinate() {
    let area = egui::Rect::from_min_size(egui::pos2(0., 0.), egui::vec2(1000., 500.));
    let p = egui::pos2(750., 350.);
    let center = [-74.1854, 40.8068];
    let a = map_geo(center, 4096., area, p);
    let b = map_geo(
        map_zoom_at(center, 4096., MAX_MAP_ZOOM, area, p),
        MAX_MAP_ZOOM,
        area,
        p,
    );
    assert!((a[0] - b[0]).abs() < 1e-10 && (a[1] - b[1]).abs() < 1e-10);
}
