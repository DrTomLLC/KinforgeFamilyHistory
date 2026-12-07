//! Read-only comparison of recorded assertions. Source records are not
//! assumed independent, and textual differences are not proof of contradiction.
use eframe::egui;
use kinforge_core::models::*;
use std::collections::{BTreeMap, BTreeSet};
fn key(s: &str) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}
type GroupKey = (PersonId, String);
struct Group<'a> {
    person: PersonId,
    field: String,
    claims: Vec<&'a EvidenceClaim>,
    values: usize,
    sources: usize,
}
fn groups<'a>(
    claims: &'a [EvidenceClaim],
    person: Option<&PersonId>,
    query: &str,
) -> Vec<Group<'a>> {
    let mut index: BTreeMap<(String, String), Vec<&EvidenceClaim>> = BTreeMap::new();
    for claim in claims {
        if person.is_some_and(|id| id != &claim.person_id) {
            continue;
        }
        index
            .entry((claim.person_id.to_string(), key(&claim.field)))
            .or_default()
            .push(claim);
    }
    let q = key(query);
    let mut result: Vec<_> = index
        .into_values()
        .filter_map(|mut claims| {
            if !claims
                .iter()
                .any(|c| key(&c.field).contains(&q) || key(&c.proposed_value).contains(&q))
            {
                return None;
            }
            claims.sort_by_key(|c| (key(&c.proposed_value), c.id.to_string()));
            let values = claims
                .iter()
                .map(|c| key(&c.proposed_value))
                .collect::<BTreeSet<_>>()
                .len();
            let sources = claims
                .iter()
                .map(|c| c.source_id.to_string())
                .collect::<BTreeSet<_>>()
                .len();
            Some(Group {
                person: claims[0].person_id.clone(),
                field: claims[0].field.trim().to_owned(),
                claims,
                values,
                sources,
            })
        })
        .collect();
    result.sort_by_key(|g| {
        (
            std::cmp::Reverse(g.values > 1),
            std::cmp::Reverse(g.claims.len()),
            g.person.to_string(),
            key(&g.field),
        )
    });
    result
}
/// Counts describe recorded assertions, never independent witnesses or votes.
struct Alternative<'a> {
    value: &'a str,
    sources: BTreeSet<String>,
    supported: usize,
    rejected: usize,
    unresolved: usize,
}
fn alternatives<'a>(claims: &[&'a EvidenceClaim]) -> Vec<Alternative<'a>> {
    let mut variants = BTreeMap::new();
    for &c in claims {
        let a = variants
            .entry(key(&c.proposed_value))
            .or_insert_with(|| Alternative {
                value: &c.proposed_value,
                sources: BTreeSet::new(),
                supported: 0,
                rejected: 0,
                unresolved: 0,
            });
        a.sources.insert(c.source_id.to_string());
        match c.status {
            ClaimStatus::Supported => a.supported += 1,
            ClaimStatus::Rejected => a.rejected += 1,
            ClaimStatus::Unresolved => a.unresolved += 1,
        }
    }
    variants.into_values().collect()
}
fn alternative_matrix(ui: &mut egui::Ui, claims: &[&EvidenceClaim]) {
    egui::CollapsingHeader::new("Recorded alternatives")
        .default_open(true)
        .show(ui, |ui| {
            ui.small("Counts are recorded review statuses and distinct source records, not confidence scores or independent witnesses. A source may appear under multiple alternatives.");
            for a in alternatives(claims) {
                ui.separator();
                ui.add(egui::Label::new(egui::RichText::new(a.value).strong()).wrap());
                ui.horizontal_wrapped(|ui| {
                    ui.label(format!("{} source record(s)", a.sources.len()));
                    ui.colored_label(egui::Color32::from_rgb(136, 216, 186), format!("{} supported", a.supported));
                    ui.colored_label(egui::Color32::from_rgb(236, 155, 144), format!("{} rejected", a.rejected));
                    ui.colored_label(egui::Color32::from_rgb(242, 195, 115), format!("{} unresolved", a.unresolved));
                });
            }
        });
}
#[derive(Default)]
pub(crate) struct Studio {
    group: Option<GroupKey>,
    left: Option<ClaimId>,
    right: Option<ClaimId>,
}
pub(crate) enum Action {
    Review(ClaimId),
    Source(SourceId),
    Documents(SourceId),
}
fn name(people: &[Person], id: &PersonId) -> String {
    people
        .iter()
        .find(|p| &p.id == id)
        .map(Person::display_name)
        .unwrap_or_else(|| "Missing individual".into())
}
fn source_title<'a>(sources: &'a [Source], id: &SourceId) -> &'a str {
    sources
        .iter()
        .find(|s| &s.id == id)
        .map(|s| s.title.as_str())
        .unwrap_or("Missing source record")
}
fn short(s: &str, max: usize) -> String {
    let mut chars = s.chars();
    let mut text = chars.by_ref().take(max).collect::<String>();
    if chars.next().is_some() {
        text.push_str("...");
    }
    text
}
fn selection_title(c: &EvidenceClaim) -> String {
    format!("{} | {}", short(&c.proposed_value, 30), c.status)
}
fn title(c: &EvidenceClaim, sources: &[Source]) -> String {
    format!(
        "{} | {} | {}",
        short(&c.proposed_value, 40),
        c.status,
        short(source_title(sources, &c.source_id), 52)
    )
}
fn card(ui: &mut egui::Ui, c: &EvidenceClaim, sources: &[Source], action: &mut Option<Action>) {
    egui::Frame::group(ui.style())
        .inner_margin(14)
        .show(ui, |ui| {
            let color = match c.status {
                ClaimStatus::Supported => egui::Color32::from_rgb(136, 216, 186),
                ClaimStatus::Rejected => egui::Color32::from_rgb(236, 155, 144),
                ClaimStatus::Unresolved => egui::Color32::from_rgb(242, 195, 115),
            };
            ui.colored_label(color, egui::RichText::new(format!("{}", c.status)).strong());
            ui.add(
                egui::Label::new(egui::RichText::new(&c.proposed_value).size(22.).strong()).wrap(),
            );
            ui.separator();
            ui.strong("Source record");
            ui.add(egui::Label::new(source_title(sources, &c.source_id)).wrap());
            if let Some(s) = sources.iter().find(|s| s.id == c.source_id) {
                for (label, value) in [
                    ("Repository", s.repository.as_deref()),
                    ("Publication", s.publication.as_deref()),
                    ("Author", s.author.as_deref()),
                ] {
                    if let Some(value) = value {
                        ui.label(format!("{label}: {value}"));
                    }
                }
            }
            ui.label(format!(
                "Locator: {}",
                c.locator.as_deref().unwrap_or("Not recorded")
            ));
            ui.label(format!(
                "{} source | {} information | {} evidence",
                c.source_kind, c.information_kind, c.evidence_kind
            ));
            ui.horizontal_wrapped(|ui| {
                if crate::tracked_control(
                    ui.small_button("Source details"),
                    &format!("compare-source:{}", c.id),
                )
                .clicked()
                {
                    *action = Some(Action::Source(c.source_id.clone()));
                }
                if crate::tracked_control(
                    ui.small_button("Original documents"),
                    &format!("compare-documents:{}", c.id),
                )
                .clicked()
                {
                    *action = Some(Action::Documents(c.source_id.clone()));
                }
            });
            ui.separator();
            for (label, value) in [
                ("Diplomatic transcription", c.transcription.as_deref()),
                ("Translation", c.translation.as_deref()),
                ("Translation provenance", c.translation_notes.as_deref()),
                ("Assessment reasoning", c.rationale.as_deref()),
            ] {
                ui.strong(label);
                ui.add(egui::Label::new(value.unwrap_or("Not recorded")).wrap());
                ui.add_space(8.);
            }
            if crate::tracked_control(
                ui.button("Review assertion"),
                &format!("compare-review:{}", c.id),
            )
            .clicked()
            {
                *action = Some(Action::Review(c.id.clone()));
            }
        });
}
impl Studio {
    pub(crate) fn show(
        &mut self,
        ui: &mut egui::Ui,
        claims: &[EvidenceClaim],
        people: &[Person],
        sources: &[Source],
        person: Option<&PersonId>,
        query: &str,
    ) -> Option<Action> {
        let groups = groups(claims, person, query);
        let count = groups.iter().filter(|g| g.values > 1).count();
        ui.label(
            egui::RichText::new(format!(
                "{count} groups with differing recorded values | {} matching research questions",
                groups.len()
            ))
            .strong(),
        );
        ui.small("Textual alternatives are not automatically contradictions. Separate source records do not establish independent evidence.");
        if groups.is_empty() {
            ui.label("No matching assertions.");
            return None;
        }
        let index = groups
            .iter()
            .position(|g| self.group.as_ref() == Some(&(g.person.clone(), key(&g.field))))
            .unwrap_or(0);
        let mut chosen = index;
        egui::ComboBox::from_id_salt("research_question")
            .width(ui.available_width().min(620.))
            .selected_text(format!(
                "{} / {}",
                short(&name(people, &groups[index].person), 40),
                short(&groups[index].field, 35)
            ))
            .show_ui(ui, |ui| {
                for (i, g) in groups.iter().enumerate() {
                    ui.selectable_value(
                        &mut chosen,
                        i,
                        format!(
                            "{} / {} - {} assertion(s), {} recorded value(s)",
                            name(people, &g.person),
                            g.field,
                            g.claims.len(),
                            g.values
                        ),
                    );
                }
            });
        let g = &groups[chosen];
        let new_key = (g.person.clone(), key(&g.field));
        if self.group.as_ref() != Some(&new_key) {
            self.group = Some(new_key);
            self.left = None;
            self.right = None;
        }
        let left = g
            .claims
            .iter()
            .position(|c| self.left.as_ref() == Some(&c.id))
            .unwrap_or(0);
        let right = g
            .claims
            .iter()
            .position(|c| self.right.as_ref() == Some(&c.id))
            .filter(|i| *i != left)
            .or_else(|| {
                g.claims
                    .iter()
                    .position(|c| key(&c.proposed_value) != key(&g.claims[left].proposed_value))
            })
            .or_else(|| (0..g.claims.len()).find(|i| *i != left));
        ui.label(format!(
            "{} assertion(s) / {} recorded value(s) / {} source record(s)",
            g.claims.len(),
            g.values,
            g.sources
        ));
        let mut action = None;
        let mut selected_left = left;
        let mut selected_right = right;
        ui.horizontal_wrapped(|ui| {
            let width = (ui.available_width() * 0.46).clamp(120., 280.);
            egui::ComboBox::from_id_salt("compare_left")
                .width(width)
                .selected_text(selection_title(g.claims[left]))
                .show_ui(ui, |ui| {
                    for (i, c) in g.claims.iter().enumerate() {
                        ui.selectable_value(&mut selected_left, i, title(c, sources));
                    }
                });
            if g.claims.len() > 1 {
                if selected_right == Some(selected_left) {
                    selected_right = (0..g.claims.len()).find(|i| *i != selected_left);
                }
                egui::ComboBox::from_id_salt("compare_right")
                    .width(width)
                    .selected_text(selection_title(g.claims[selected_right.unwrap()]))
                    .show_ui(ui, |ui| {
                        for (i, c) in g.claims.iter().enumerate() {
                            if i != selected_left {
                                ui.selectable_value(
                                    &mut selected_right,
                                    Some(i),
                                    title(c, sources),
                                );
                            }
                        }
                    });
            }
        });
        self.left = Some(g.claims[selected_left].id.clone());
        self.right = selected_right.map(|i| g.claims[i].id.clone());
        if let Some(i) = selected_right {
            if g.claims[selected_left].source_id == g.claims[i].source_id {
                ui.colored_label(
                    egui::Color32::from_rgb(242, 195, 115),
                    "Both assertions refer to the same source record.",
                );
            }
        }
        egui::ScrollArea::vertical()
            .id_salt("compare_evidence")
            .show(ui, |ui| {
                alternative_matrix(ui, &g.claims);
                ui.separator();
                if let Some(i) = selected_right {
                    if ui.available_width() >= 1000. {
                        ui.columns(2, |cols| {
                            card(&mut cols[0], g.claims[selected_left], sources, &mut action);
                            card(&mut cols[1], g.claims[i], sources, &mut action);
                        });
                    } else {
                        card(ui, g.claims[selected_left], sources, &mut action);
                        card(ui, g.claims[i], sources, &mut action);
                    }
                } else {
                    card(ui, g.claims[selected_left], sources, &mut action);
                }
            });
        action
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn groups_preserve_alternatives_and_do_not_mix_people_or_count_sources_as_votes() {
        let p = PersonId::new();
        let s = SourceId::new();
        let mut a = EvidenceClaim::new(p.clone(), s.clone());
        a.field = " Mother ".into();
        a.proposed_value = "Reading A".into();
        let mut b = EvidenceClaim::new(p.clone(), s);
        b.field = "mother".into();
        b.proposed_value = "Reading B".into();
        let mut c = b.clone();
        c.id = ClaimId::new();
        c.proposed_value = " reading   B ".into();
        let mut d = a.clone();
        d.person_id = PersonId::new();
        d.id = ClaimId::new();
        let all = [a, b, c, d];
        let results = groups(&all, Some(&p), "Reading A");
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].claims.len(), 3);
        assert_eq!(results[0].values, 2);
        assert_eq!(results[0].sources, 1);
        assert_eq!(groups(&all, None, "").len(), 2);
    }

    #[test]
    fn alternatives_keep_review_statuses_and_deduplicate_sources_within_each_value() {
        let p = PersonId::new();
        let s = SourceId::new();
        let mut a = EvidenceClaim::new(p.clone(), s.clone());
        a.proposed_value = "Reading A".into();
        a.status = ClaimStatus::Supported;
        let mut b = EvidenceClaim::new(p.clone(), s.clone());
        b.proposed_value = " reading   a ".into();
        b.status = ClaimStatus::Rejected;
        let mut c = EvidenceClaim::new(p.clone(), SourceId::new());
        c.proposed_value = "Reading A".into();
        c.status = ClaimStatus::Unresolved;
        let mut d = EvidenceClaim::new(p, s);
        d.proposed_value = "Reading B".into();
        d.status = ClaimStatus::Unresolved;
        let variants = alternatives(&[&a, &b, &c, &d]);
        assert_eq!(variants.len(), 2);
        assert_eq!(variants[0].sources.len(), 2);
        assert_eq!(
            (
                variants[0].supported,
                variants[0].rejected,
                variants[0].unresolved
            ),
            (1, 1, 1)
        );
        assert_eq!(variants[1].sources.len(), 1);
        assert_eq!(variants[1].unresolved, 1);
        assert_eq!(a.proposed_value, "Reading A");
        assert_eq!(b.proposed_value, " reading   a ");
    }
}
