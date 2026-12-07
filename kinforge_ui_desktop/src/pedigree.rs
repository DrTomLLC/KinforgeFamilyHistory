use super::*;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug, PartialEq, Eq)]
enum Slot {
    Recorded(PersonId),
    Missing,
    Ambiguous(Vec<PersonId>),
    Cycle(PersonId),
    Unavailable(PersonId),
}
struct Node {
    generation: usize,
    position: usize,
    parent: Option<usize>,
    slot: Slot,
}
fn build(
    root: &PersonId,
    people: &[Person],
    relationships: &[Relationship],
    depth: usize,
) -> Vec<Node> {
    let ids: HashSet<_> = people.iter().map(|p| p.id.clone()).collect();
    let mut parents: HashMap<PersonId, Vec<PersonId>> = HashMap::new();
    for r in relationships
        .iter()
        .filter(|r| r.rel_type == RelationshipType::ParentChild)
    {
        parents
            .entry(r.person2_id.clone())
            .or_default()
            .push(r.person1_id.clone());
    }
    for list in parents.values_mut() {
        list.sort_by_cached_key(PersonId::as_str);
        list.dedup();
    }
    let mut nodes = vec![Node {
        generation: 0,
        position: 0,
        parent: None,
        slot: Slot::Recorded(root.clone()),
    }];
    let mut index = 0;
    while index < nodes.len() {
        let node = &nodes[index];
        let generation = node.generation + 1;
        let position = node.position * 2;
        if generation <= depth.min(5) {
            if let Slot::Recorded(id) = &node.slot {
                let candidates = parents.get(id).cloned().unwrap_or_default();
                if candidates.len() > 2 {
                    nodes.push(Node {
                        generation,
                        position,
                        parent: Some(index),
                        slot: Slot::Ambiguous(candidates),
                    });
                } else {
                    let mut lineage = HashSet::new();
                    let mut at = Some(index);
                    while let Some(i) = at {
                        if let Slot::Recorded(id) = &nodes[i].slot {
                            lineage.insert(id.clone());
                        }
                        at = nodes[i].parent;
                    }
                    for offset in 0..2 {
                        let slot = match candidates.get(offset) {
                            None => Slot::Missing,
                            Some(id) if lineage.contains(id) => Slot::Cycle(id.clone()),
                            Some(id) if !ids.contains(id) => Slot::Unavailable(id.clone()),
                            Some(id) => Slot::Recorded(id.clone()),
                        };
                        nodes.push(Node {
                            generation,
                            position: position + offset,
                            parent: Some(index),
                            slot,
                        });
                    }
                }
            }
        }
        index += 1;
    }
    nodes
}
/// Compact sparse branches without compressing recorded ancestral positions together.
fn vertical_slots(nodes: &[Node]) -> (Vec<f32>, usize) {
    fn assign(index: usize, children: &[Vec<usize>], slots: &mut [f32], next: &mut usize) -> f32 {
        let branch = &children[index];
        let position = if branch.is_empty() {
            let position = *next as f32 + 0.5;
            *next += 1;
            position
        } else {
            let mut sum = 0.;
            for &child in branch {
                sum += assign(child, children, slots, next);
            }
            sum / branch.len() as f32
        };
        slots[index] = position;
        position
    }
    let mut children = vec![Vec::new(); nodes.len()];
    for (index, node) in nodes.iter().enumerate() {
        if let Some(parent) = node.parent {
            children[parent].push(index);
        }
    }
    let mut slots = vec![0.; nodes.len()];
    let mut next = 0;
    if !nodes.is_empty() {
        assign(0, &children, &mut slots, &mut next);
    }
    (slots, next)
}
pub(super) fn show(
    ui: &mut egui::Ui,
    root: &PersonId,
    people: &[Person],
    relationships: &[Relationship],
    depth: usize,
    zoom: f32,
) -> Option<PersonId> {
    let depth = depth.clamp(1, 5);
    let nodes = build(root, people, relationships, depth);
    let names: HashMap<_, _> = people
        .iter()
        .map(|p| (p.id.clone(), p.display_name()))
        .collect();
    let name = |id: &PersonId| {
        names
            .get(id)
            .map(String::as_str)
            .unwrap_or("Unavailable individual")
    };
    let mut selected = None;
    let recorded = nodes
        .iter()
        .filter(|n| matches!(n.slot, Slot::Recorded(_)))
        .count();
    let missing = nodes
        .iter()
        .filter(|n| matches!(n.slot, Slot::Missing))
        .count();
    ui.label(format!(
        "{recorded} recorded ancestral positions | {missing} missing parent records"
    ));
    ui.label("Biological links only. Parent order is not a father/mother assignment. Unrecorded branches stop at the first gap.");
    egui::ScrollArea::both()
        .id_salt("pedigree-chart")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let card = egui::vec2(210., 58.) * zoom;
            let dx = 255. * zoom;
            let step = 82. * zoom;
            let (slots, leaves) = vertical_slots(&nodes);
            let h = leaves.max(1) as f32 * step;
            let w = (depth + 1) as f32 * dx;
            let (area, _) =
                ui.allocate_exact_size(egui::vec2(w + 16., h + 54.), egui::Sense::hover());
            let painter = ui.painter();
            for generation in 0..=depth {
                let label = if generation == 0 {
                    "Selected individual".into()
                } else {
                    format!("Generation {generation}")
                };
                painter.text(
                    area.min + egui::vec2(generation as f32 * dx + 8., 14.),
                    egui::Align2::LEFT_CENTER,
                    label,
                    egui::FontId::proportional(13. * zoom),
                    ui.visuals().text_color(),
                );
            }
            let rects: Vec<_> = nodes
                .iter()
                .enumerate()
                .map(|(i, node)| {
                    let center = area.min
                        + egui::vec2(
                            8. + node.generation as f32 * dx + card.x / 2.,
                            40. + slots[i] * step,
                        );
                    egui::Rect::from_center_size(center, card)
                })
                .collect();
            let stroke = egui::Stroke::new(1.5_f32, egui::Color32::from_rgb(105, 153, 169));
            for (i, node) in nodes.iter().enumerate() {
                if let Some(parent) = node.parent {
                    let a = rects[parent].right_center();
                    let b = rects[i].left_center();
                    let middle = (a.x + b.x) / 2.;
                    painter.add(egui::Shape::line(
                        vec![a, egui::pos2(middle, a.y), egui::pos2(middle, b.y), b],
                        stroke,
                    ));
                }
            }
            for (i, node) in nodes.iter().enumerate() {
                let rect = rects[i];
                let (title, subtitle, id) = match &node.slot {
                    Slot::Recorded(id) => (
                        name(id).to_string(),
                        if node.generation == 0 {
                            "Focal individual"
                        } else {
                            "Recorded parent"
                        },
                        Some(id),
                    ),
                    Slot::Missing => ("Parent not recorded".into(), "Research gap", None),
                    Slot::Ambiguous(ids) => (
                        format!("{} recorded parent links", ids.len()),
                        "Review ancestry conflict",
                        None,
                    ),
                    Slot::Cycle(id) => (name(id).into(), "Cycle - branch stopped", None),
                    Slot::Unavailable(_) => (
                        "Unavailable individual".into(),
                        "Missing linked record",
                        None,
                    ),
                };
                let fill = if id.is_some() {
                    ui.visuals().widgets.inactive.bg_fill
                } else {
                    ui.visuals().extreme_bg_color
                };
                let border = if node.generation == 0 {
                    egui::Color32::from_rgb(113, 198, 220)
                } else if id.is_none() {
                    egui::Color32::from_rgb(143, 122, 94)
                } else {
                    ui.visuals().widgets.inactive.bg_stroke.color
                };
                painter.rect(
                    rect,
                    7.,
                    fill,
                    egui::Stroke::new(1.3_f32, border),
                    egui::StrokeKind::Inside,
                );
                let galley = painter.layout(
                    title.clone(),
                    egui::FontId::proportional(13.5 * zoom),
                    ui.visuals().text_color(),
                    card.x - 18. * zoom,
                );
                let clip = painter.with_clip_rect(rect.shrink(5.));
                clip.galley(
                    rect.min + egui::vec2(9. * zoom, 7. * zoom),
                    galley,
                    ui.visuals().text_color(),
                );
                clip.text(
                    rect.left_bottom() + egui::vec2(9. * zoom, -9. * zoom),
                    egui::Align2::LEFT_BOTTOM,
                    subtitle,
                    egui::FontId::proportional(10.5 * zoom),
                    ui.visuals().weak_text_color(),
                );
                if let Some(id) = id {
                    if crate::tracked_control(
                        ui.interact(rect, ui.id().with(("pedigree", i)), egui::Sense::click()),
                        &format!("pedigree-node:{}", id),
                    )
                    .on_hover_text(title)
                    .clicked()
                    {
                        selected = Some(id.clone());
                    }
                } else if let Slot::Ambiguous(ids) = &node.slot {
                    ui.interact(
                        rect,
                        ui.id().with(("pedigree-conflict", i)),
                        egui::Sense::hover(),
                    )
                    .on_hover_text(ids.iter().map(&name).collect::<Vec<_>>().join("\n"));
                }
            }
        });
    selected
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn missing_parents_repeated_ancestors_and_conflicts_are_explicit() {
        let a = Person::new(Sex::Unknown);
        let b = Person::new(Sex::Unknown);
        let c = Person::new(Sex::Unknown);
        let d = Person::new(Sex::Unknown);
        let people = vec![a.clone(), b.clone(), c.clone(), d.clone()];
        let edge = |parent: &Person, child: &Person| {
            Relationship::new(
                RelationshipType::ParentChild,
                parent.id.clone(),
                child.id.clone(),
            )
        };
        let mut links = vec![edge(&b, &a), edge(&c, &a), edge(&d, &b), edge(&d, &c)];
        let nodes = build(&a.id, &people, &links, 2);
        assert_eq!(nodes.len(), 7);
        assert_eq!(
            nodes
                .iter()
                .filter(|n| n.slot == Slot::Recorded(d.id.clone()))
                .count(),
            2
        );
        assert_eq!(nodes.iter().filter(|n| n.slot == Slot::Missing).count(), 2);
        links.push(edge(&d, &a));
        let conflict = build(&a.id, &people, &links, 5);
        assert_eq!(conflict.len(), 2);
        assert!(matches!(&conflict[1].slot,Slot::Ambiguous(ids) if ids.len()==3));
    }
}
