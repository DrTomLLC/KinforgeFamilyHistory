use super::*;
use std::collections::{HashMap, HashSet};

#[derive(Default)]
pub(crate) struct Dashboard {
    data: Option<Result<Data, String>>,
}

struct Data {
    people: Vec<Person>,
    conflicts: Vec<Vec<EvidenceClaim>>,
    missing: Vec<(PersonId, String)>,
    duplicates: Vec<Vec<Person>>,
    tasks: Vec<Task>,
    uncited: Vec<(PersonId, Event)>,
}

pub(crate) enum Action {
    Person(PersonId),
    Claim(EvidenceClaim),
    Task(Task),
}

fn conflict_groups(claims: Vec<EvidenceClaim>) -> Vec<Vec<EvidenceClaim>> {
    let mut groups: HashMap<(PersonId, String), Vec<EvidenceClaim>> = HashMap::new();
    for c in claims {
        groups
            .entry((c.person_id.clone(), c.field.trim().to_lowercase()))
            .or_default()
            .push(c);
    }
    let mut conflicts: Vec<_> = groups
        .into_values()
        .filter(|v| {
            v.iter()
                .map(|c| c.proposed_value.trim().to_lowercase())
                .collect::<HashSet<_>>()
                .len()
                > 1
        })
        .collect();
    conflicts.sort_by_cached_key(|v| (v[0].person_id.as_str(), v[0].field.to_lowercase()));
    conflicts
}

fn missing_fields(people: &[Person], events: &[Event]) -> Vec<(PersonId, String)> {
    let mut birth = HashSet::new();
    let mut death = HashSet::new();
    for e in events {
        match e.event_type {
            EventType::Birth => {
                birth.insert(e.person_id.clone());
            }
            EventType::Death => {
                death.insert(e.person_id.clone());
            }
            _ => {}
        }
    }
    let mut missing = Vec::new();
    for p in people {
        if !birth.contains(&p.id) {
            missing.push((p.id.clone(), "Birth event not recorded".into()));
        }
        // Do not treat a missing death event as proof that a person is deceased.
        if !death.contains(&p.id) {
            missing.push((
                p.id.clone(),
                "Death event not recorded (may be living)".into(),
            ));
        }
    }
    missing
}

fn duplicate_candidates(people: &[Person]) -> Vec<Vec<Person>> {
    let mut groups: HashMap<String, Vec<Person>> = HashMap::new();
    for p in people {
        if p.names.is_empty() {
            continue;
        }
        let name = p
            .display_name()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase();
        if !name.is_empty() && name != "(unnamed)" {
            groups.entry(name).or_default().push(p.clone());
        }
    }
    let mut groups: Vec<_> = groups.into_values().filter(|g| g.len() > 1).collect();
    groups.sort_by_cached_key(|g| g[0].display_name().to_lowercase());
    groups
}

impl Data {
    fn load(app: &Application) -> kinforge_core::KinforgeResult<Self> {
        let db = app.database();
        db.atomic(|| {
            let people = db.list_people()?;
            let events = db.list_all_events()?;
            let cited: HashSet<_> = db
                .list_all_citations()?
                .into_iter()
                .map(|c| c.event_id)
                .collect();
            let mut tasks: Vec<_> = app
                .list_tasks()?
                .into_iter()
                .filter(|t| t.status != TaskStatus::Done)
                .collect();
            tasks.sort_by_key(|t| match t.priority {
                TaskPriority::High => 0,
                TaskPriority::Medium => 1,
                TaskPriority::Low => 2,
            });
            let conflicts = conflict_groups(app.list_claims()?);
            let missing = missing_fields(&people, &events);
            let duplicates = duplicate_candidates(&people);
            let uncited = events
                .into_iter()
                .filter(|e| !cited.contains(&e.id))
                .map(|e| (e.person_id.clone(), e))
                .collect();
            Ok(Self {
                people,
                conflicts,
                missing,
                duplicates,
                tasks,
                uncited,
            })
        })
    }
}

impl Dashboard {
    pub(crate) fn invalidate(&mut self) {
        self.data = None;
    }
    pub(crate) fn show(&mut self, ui: &mut egui::Ui, app: &Application) -> Option<Action> {
        let mut action = None;
        ui.horizontal_wrapped(|ui| {
            ui.heading("Research overview");
            if ui.button("Refresh records").clicked() {
                self.data = None;
            }
        });
        let d = self
            .data
            .get_or_insert_with(|| Data::load(app).map_err(|e| e.to_string()));
        let d = match d {
            Ok(d) => d,
            Err(e) => {
                ui.colored_label(egui::Color32::RED, e.as_str());
                return None;
            }
        };
        let names: HashMap<_, _> = d
            .people
            .iter()
            .map(|p| (p.id.clone(), p.display_name()))
            .collect();
        let name = |id: &PersonId| {
            names
                .get(id)
                .map(String::as_str)
                .unwrap_or("Missing person record")
        };
        ui.horizontal_wrapped(|ui| {
            for (value, label, accent) in [
                (
                    d.conflicts.len(),
                    "Competing fields",
                    desktop_style::tone(ui, [244, 185, 111], [128, 70, 15]),
                ),
                (
                    d.tasks.len(),
                    "Open tasks",
                    desktop_style::tone(ui, [151, 218, 233], [20, 96, 126]),
                ),
                (
                    d.missing.len(),
                    "Missing vital events",
                    desktop_style::tone(ui, [190, 204, 220], [52, 74, 95]),
                ),
                (
                    d.uncited.len(),
                    "Uncited events",
                    desktop_style::tone(ui, [244, 185, 111], [128, 70, 15]),
                ),
                (
                    d.duplicates.len(),
                    "Name-match groups",
                    desktop_style::tone(ui, [190, 204, 220], [52, 74, 95]),
                ),
            ] {
                desktop_style::metric_tile(ui, value, label, accent);
            }
        });
        ui.label("Review prompts are not findings. Missing dates and shared names do not establish identity or death.");
        egui::ScrollArea::vertical()
            .id_salt("research_dashboard")
            .show(ui, |ui| {
                let conflicts = |ui: &mut egui::Ui, action: &mut Option<Action>| {
                    ui.heading("Evidence review");
                    ui.small(format!(
                        "{} fields with competing recorded values",
                        d.conflicts.len()
                    ));
                    for group in &d.conflicts {
                        egui::Frame::new()
                            .fill(ui.visuals().faint_bg_color)
                            .corner_radius(8.)
                            .inner_margin(12)
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                ui.strong(name(&group[0].person_id));
                                ui.small(&group[0].field);
                                for claim in group {
                                    ui.separator();
                                    ui.label(egui::RichText::new(&claim.proposed_value).strong());
                                    ui.horizontal_wrapped(|ui| {
                                        ui.small(claim.status.to_string());
                                        if ui.button("Review assertion").clicked() {
                                            *action = Some(Action::Claim(claim.clone()));
                                        }
                                    });
                                }
                            });
                    }
                    if d.conflicts.is_empty() {
                        ui.label("No competing recorded values found.");
                    }
                };
                let tasks = |ui: &mut egui::Ui, action: &mut Option<Action>| {
                    ui.heading("Research queue");
                    ui.small(format!("{} open tasks", d.tasks.len()));
                    for t in &d.tasks {
                        egui::Frame::new()
                            .fill(ui.visuals().faint_bg_color)
                            .corner_radius(8.)
                            .inner_margin(12)
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                ui.small(format!("{} priority | {}", t.priority, t.status));
                                ui.label(egui::RichText::new(&t.description).strong());
                                if let Some(id) = &t.person_id {
                                    ui.small(name(id));
                                }
                                if ui.button("Open task").clicked() {
                                    *action = Some(Action::Task(t.clone()));
                                }
                            });
                    }
                    if d.tasks.is_empty() {
                        ui.label("No open research tasks.");
                    }
                };
                if ui.available_width() >= 850. {
                    ui.columns(2, |columns| {
                        conflicts(&mut columns[0], &mut action);
                        tasks(&mut columns[1], &mut action);
                    });
                } else {
                    conflicts(ui, &mut action);
                    ui.add_space(12.);
                    tasks(ui, &mut action);
                }
                ui.add_space(12.);
                ui.heading("Additional review");
                egui::CollapsingHeader::new("Unrecorded vital events").show(ui, |ui| {
                    for (id, issue) in &d.missing {
                        ui.horizontal_wrapped(|ui| {
                            if ui.link(name(id)).clicked() {
                                action = Some(Action::Person(id.clone()));
                            }
                            ui.label(issue);
                        });
                    }
                });
                egui::CollapsingHeader::new("Events without citations").show(ui, |ui| {
                    for (id, event) in &d.uncited {
                        ui.horizontal_wrapped(|ui| {
                            if ui.link(name(id)).clicked() {
                                action = Some(Action::Person(id.clone()));
                            }
                            ui.label(format!(
                                "{} | {}",
                                event.event_type,
                                event
                                    .date
                                    .as_ref()
                                    .map(ToString::to_string)
                                    .unwrap_or_else(|| "Undated".into())
                            ));
                        });
                    }
                });
                egui::CollapsingHeader::new("Possible duplicates — exact name matches only").show(
                    ui,
                    |ui| {
                        for group in &d.duplicates {
                            ui.group(|ui| {
                                ui.strong(group[0].display_name());
                                for p in group {
                                    if ui
                                        .link(p.display_name())
                                        .on_hover_text(p.id.as_str())
                                        .clicked()
                                    {
                                        action = Some(Action::Person(p.id.clone()));
                                    }
                                }
                            });
                        }
                    },
                );
            });
        action
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn conflicts_group_by_person_and_normalized_field_not_by_surname() {
        let a = PersonId::new();
        let b = PersonId::new();
        let source = SourceId::new();
        let claim = |id: PersonId, field: &str, value: &str| {
            let mut c = EvidenceClaim::new(id, source.clone());
            c.field = field.into();
            c.proposed_value = value.into();
            c
        };
        let groups = conflict_groups(vec![
            claim(a.clone(), "Mother", "Anna"),
            claim(a.clone(), " mother ", "Maria"),
            claim(b, "Mother", "Maria"),
        ]);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].len(), 2);
        assert_eq!(groups[0][0].person_id, a);
    }
}
