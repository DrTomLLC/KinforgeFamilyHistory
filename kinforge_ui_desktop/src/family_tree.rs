use eframe::egui;
#[path = "pedigree.rs"]
mod pedigree;
#[path = "spatial_tree.rs"]
mod spatial_tree;
use kinforge_core::models::*;
use std::collections::{HashMap, HashSet, VecDeque};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Direction {
    Family,
    Extended,
    Ancestors,
    Descendants,
}

pub(crate) struct Tree {
    pub direction: Direction,
    pub depth: usize,
    pub zoom: f32,
    export_path: String,
    export_status: String,
    last_focal: Option<PersonId>,
    biological_only: bool,
    spatial: spatial_tree::Spatial,
    show_spatial: bool,
    show_pedigree: bool,
    path_target: Option<PersonId>,
    path_search: String,
}

impl Default for Tree {
    fn default() -> Self {
        Self {
            direction: Direction::Family,
            depth: 4,
            zoom: 1.0,
            export_path: String::new(),
            export_status: String::new(),
            last_focal: None,
            biological_only: false,
            spatial: spatial_tree::Spatial::default(),
            show_spatial: false,
            show_pedigree: false,
            path_target: None,
            path_search: String::new(),
        }
    }
}

const MAX_NODES: usize = 300;

#[derive(Debug)]
struct Graph {
    levels: Vec<Vec<PersonId>>,
    edges: Vec<Relationship>,
    truncated: bool,
}

fn parental(kind: &RelationshipType) -> bool {
    matches!(
        kind,
        RelationshipType::ParentChild
            | RelationshipType::AdoptiveParent
            | RelationshipType::StepParent
            | RelationshipType::Foster
    )
}

fn graph(
    root: &PersonId,
    relationships: &[Relationship],
    people: &[Person],
    direction: Direction,
    depth: usize,
) -> Graph {
    let names: HashMap<_, _> = people
        .iter()
        .map(|p| (p.id.clone(), p.display_name()))
        .collect();
    let mut adjacency: HashMap<PersonId, Vec<&Relationship>> = HashMap::new();
    for r in relationships {
        adjacency.entry(r.person1_id.clone()).or_default().push(r);
        adjacency.entry(r.person2_id.clone()).or_default().push(r);
    }
    let depth = depth.clamp(1, 8);
    let mut levels = vec![vec![root.clone()]];
    let mut seen = HashSet::from([root.clone()]);
    let mut queue = VecDeque::from([(root.clone(), 0usize)]);
    let mut used = HashSet::new();
    let mut edges = Vec::new();
    let mut truncated = false;
    while let Some((id, level)) = queue.pop_front() {
        if level
            >= if direction == Direction::Family {
                1
            } else {
                depth
            }
        {
            continue;
        }
        let mut neighbors: Vec<_> = adjacency
            .get(&id)
            .into_iter()
            .flatten()
            .filter_map(|r| {
                let forward = r.person1_id == id;
                let other = if forward {
                    &r.person2_id
                } else {
                    &r.person1_id
                };
                let include = match direction {
                    Direction::Family | Direction::Extended => true,
                    Direction::Ancestors => parental(&r.rel_type) && !forward,
                    Direction::Descendants => parental(&r.rel_type) && forward,
                };
                (include && names.contains_key(other)).then_some((other, *r))
            })
            .collect();
        neighbors.sort_by_cached_key(|(other, r)| {
            (
                names
                    .get(*other)
                    .cloned()
                    .unwrap_or_default()
                    .to_lowercase(),
                other.as_str(),
                r.id.as_str(),
            )
        });
        for (other, r) in neighbors {
            if !seen.contains(other) {
                if seen.len() >= MAX_NODES {
                    truncated = true;
                    continue;
                }
                seen.insert(other.clone());
                if levels.len() <= level + 1 {
                    levels.push(Vec::new());
                }
                levels[level + 1].push(other.clone());
                queue.push_back((other.clone(), level + 1));
            }
            if used.insert(r.id.clone()) {
                edges.push(r.clone());
            }
        }
    }
    if direction == Direction::Family || direction == Direction::Extended {
        for r in relationships {
            if seen.contains(&r.person1_id)
                && seen.contains(&r.person2_id)
                && used.insert(r.id.clone())
            {
                edges.push(r.clone());
            }
        }
    }
    // Keep relatives adjacent to the previous generation where possible. Identity
    // and edges remain unchanged; this is presentation-only ordering.
    let mut neighbors: HashMap<PersonId, Vec<PersonId>> = HashMap::new();
    for r in &edges {
        neighbors
            .entry(r.person1_id.clone())
            .or_default()
            .push(r.person2_id.clone());
        neighbors
            .entry(r.person2_id.clone())
            .or_default()
            .push(r.person1_id.clone());
    }
    for i in 1..levels.len() {
        let positions: HashMap<_, _> = levels[i - 1]
            .iter()
            .enumerate()
            .map(|(index, id)| (id.clone(), index as f64))
            .collect();
        levels[i].sort_by_cached_key(|id| {
            let attached: Vec<_> = neighbors
                .get(id)
                .into_iter()
                .flatten()
                .filter_map(|n| positions.get(n).copied())
                .collect();
            let rank = if attached.is_empty() {
                f64::MAX
            } else {
                attached.iter().sum::<f64>() / attached.len() as f64
            };
            (
                rank.to_bits(),
                names.get(id).cloned().unwrap_or_default().to_lowercase(),
                id.as_str(),
            )
        });
    }
    Graph {
        levels,
        edges,
        truncated,
    }
}

pub(crate) fn relation_label(r: &Relationship, focal: &PersonId) -> &'static str {
    let forward = &r.person1_id == focal;
    match r.rel_type {
        RelationshipType::ParentChild => {
            if forward {
                "Biological child"
            } else {
                "Biological parent"
            }
        }
        RelationshipType::AdoptiveParent => {
            if forward {
                "Adopted child"
            } else {
                "Adoptive parent"
            }
        }
        RelationshipType::StepParent => {
            if forward {
                "Stepchild"
            } else {
                "Stepparent"
            }
        }
        RelationshipType::Foster => {
            if forward {
                "Foster child"
            } else {
                "Foster parent"
            }
        }
        RelationshipType::Godparent => {
            if forward {
                "Godchild"
            } else {
                "Godparent"
            }
        }
        RelationshipType::Spouse => "Spouse / partner",
        RelationshipType::Sibling => "Sibling",
        RelationshipType::HalfSibling => "Half sibling",
    }
}

fn relationship_color(kind: &RelationshipType) -> egui::Color32 {
    match kind {
        RelationshipType::ParentChild => egui::Color32::from_rgb(143, 186, 170),
        RelationshipType::AdoptiveParent => egui::Color32::from_rgb(106, 164, 225),
        RelationshipType::StepParent => egui::Color32::from_rgb(200, 153, 230),
        RelationshipType::Foster => egui::Color32::from_rgb(83, 190, 205),
        RelationshipType::Spouse => egui::Color32::from_rgb(226, 139, 157),
        RelationshipType::Sibling | RelationshipType::HalfSibling => {
            egui::Color32::from_rgb(208, 174, 103)
        }
        RelationshipType::Godparent => egui::Color32::from_rgb(167, 167, 177),
    }
}

fn shortest_path(
    start: &PersonId,
    end: &PersonId,
    relationships: &[Relationship],
    people: &[Person],
) -> Option<Vec<Relationship>> {
    let known: HashSet<_> = people.iter().map(|p| p.id.clone()).collect();
    if !known.contains(start) || !known.contains(end) {
        return None;
    }
    let mut neighbors: HashMap<PersonId, Vec<(&PersonId, &Relationship)>> = HashMap::new();
    for r in relationships {
        if known.contains(&r.person1_id) && known.contains(&r.person2_id) {
            neighbors
                .entry(r.person1_id.clone())
                .or_default()
                .push((&r.person2_id, r));
            neighbors
                .entry(r.person2_id.clone())
                .or_default()
                .push((&r.person1_id, r));
        }
    }
    for list in neighbors.values_mut() {
        list.sort_by_cached_key(|(id, r)| (id.as_str(), r.id.as_str()));
    }
    let mut queue = VecDeque::from([start.clone()]);
    let mut seen = HashSet::from([start.clone()]);
    let mut predecessor = HashMap::<PersonId, (PersonId, &Relationship)>::new();
    while let Some(id) = queue.pop_front() {
        if &id == end {
            let mut path = Vec::new();
            let mut current = id;
            while &current != start {
                let (prior, edge) = predecessor.get(&current)?;
                path.push((*edge).clone());
                current = prior.clone();
            }
            path.reverse();
            return Some(path);
        }
        for (other, edge) in neighbors.get(&id).into_iter().flatten() {
            if seen.insert((*other).clone()) {
                predecessor.insert((*other).clone(), (id.clone(), *edge));
                queue.push_back((*other).clone());
            }
        }
    }
    None
}

pub(crate) enum Action {
    Focus(PersonId),
    Profile(PersonId),
}
impl Tree {
    pub(crate) fn show(
        &mut self,
        ui: &mut egui::Ui,
        people: &[Person],
        relationships: &[Relationship],
        focal: &PersonId,
    ) -> Option<Action> {
        let names: HashMap<_, _> = people
            .iter()
            .map(|p| (p.id.clone(), p.display_name()))
            .collect();
        let name = |id: &PersonId| {
            names
                .get(id)
                .map(String::as_str)
                .unwrap_or("Missing record")
        };
        let mut action = None;
        let mut center_chart = self.last_focal.as_ref() != Some(focal);
        self.last_focal = Some(focal.clone());
        ui.heading(format!("Family of {}", name(focal)));
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.direction, Direction::Family, "Immediate family");
            ui.selectable_value(&mut self.direction, Direction::Extended, "Extended network");
            ui.selectable_value(&mut self.direction, Direction::Ancestors, "Ancestors");
            ui.selectable_value(&mut self.direction, Direction::Descendants, "Descendants");
            if self.direction != Direction::Family {
                ui.add(egui::Slider::new(&mut self.depth, 1..=8).text("Generations"));
            }
            ui.add(egui::Slider::new(&mut self.zoom, 0.6..=1.6).text("Zoom"));
            if ui.button("Reset zoom").clicked() {
                self.zoom = 1.0;
            }
            if ui.button("Recenter").clicked() {
                center_chart = true;
            }
            if super::tracked_action(ui, "Open profile").clicked() {
                action = Some(Action::Profile(focal.clone()));
            }
        });
        ui.horizontal_wrapped(|ui| {
            if ui
                .selectable_label(!self.show_spatial && !self.show_pedigree, "2D chart")
                .clicked()
            {
                self.show_spatial = false;
                self.show_pedigree = false;
            }
            if ui
                .selectable_label(self.show_pedigree, "Pedigree chart")
                .clicked()
            {
                self.show_pedigree = true;
                self.show_spatial = false;
                self.direction = Direction::Ancestors;
            }
            if ui
                .selectable_label(self.show_spatial, "3D spatial graph")
                .clicked()
            {
                self.show_spatial = true;
                self.show_pedigree = false;
            }
        });
        if self.show_pedigree {
            if self.direction != Direction::Ancestors {
                self.show_pedigree = false;
            } else {
                self.depth = self.depth.clamp(1, 5);
                if let Some(id) =
                    pedigree::show(ui, focal, people, relationships, self.depth, self.zoom)
                {
                    action = Some(Action::Focus(id));
                }
                return action;
            }
        }
        let mut highlight = HashSet::new();
        ui.collapsing("Explore relationship path",|ui|{
            ui.label("Find the shortest chain of recorded links. This is not a genetic relatedness calculation.");
            ui.horizontal_wrapped(|ui|{
                ui.add(egui::TextEdit::singleline(&mut self.path_search).hint_text("Search destination").desired_width(150.0));
                let query=self.path_search.to_lowercase();
                let title=self.path_target.as_ref().map(&name).unwrap_or("Choose destination");
                egui::ComboBox::from_id_salt("path_destination").selected_text(title).show_ui(ui,|ui|{
                    ui.selectable_value(&mut self.path_target,None,"None");
                    for p in people.iter().filter(|p|p.display_name().to_lowercase().contains(&query)){
                        ui.selectable_value(&mut self.path_target,Some(p.id.clone()),p.display_name());
                    }
                });
            });
            if let Some(target)=&self.path_target{
                match shortest_path(focal,target,relationships,people){
                    Some(path)=>{
                        ui.label(format!("{} recorded connection(s)",path.len()));
                        let mut current=focal.clone();
                        for edge in &path{
                            let next=if edge.person1_id==current{&edge.person2_id}else{&edge.person1_id};
                            ui.horizontal_wrapped(|ui|{
                                ui.label(name(&current));ui.label(relation_label(edge,&current));
                                if ui.link(name(next)).clicked(){action=Some(Action::Focus(next.clone()));}
                            });
                            highlight.insert(edge.id.clone());current=next.clone();
                        }
                        ui.label("Gold highlights indicate path links visible in the selected chart.");
                    }
                    None=>{ui.label("No recorded connection found.");}
                }
            }
        });
        if !self.show_spatial {
            ui.label("Select a card to explore that person. Open profile to edit. Scroll to pan.");
        }
        if self.direction != Direction::Family {
            ui.checkbox(&mut self.biological_only, "Biological lineage only");
        }
        let filtered;
        let records = if self.biological_only && self.direction != Direction::Family {
            filtered = relationships
                .iter()
                .filter(|r| r.rel_type == RelationshipType::ParentChild)
                .cloned()
                .collect::<Vec<_>>();
            filtered.as_slice()
        } else {
            relationships
        };
        let g = graph(focal, records, people, self.direction, self.depth);
        if g.truncated {
            ui.colored_label(
                egui::Color32::YELLOW,
                "Chart capped at 300 individuals. Select a branch or reduce generations.",
            );
        }
        ui.collapsing("Print / export this chart", |ui| {
            ui.label("Local HTML includes private family information. Choose a new file.");
            ui.horizontal_wrapped(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.export_path)
                        .hint_text("Full path to new chart.html"),
                );
                if ui.button("Export chart").clicked() {
                    let title = format!("{} — {:?}", name(focal), self.direction);
                    self.export_status = match export_chart(
                        std::path::Path::new(self.export_path.trim()),
                        &title,
                        &g,
                        &names,
                        self.direction,
                    ) {
                        Ok(()) => "Chart saved. Open the local HTML file to print.".into(),
                        Err(e) => format!("Export refused: {e}"),
                    };
                }
            });
            if !self.export_status.is_empty() {
                ui.label(&self.export_status);
            }
        });
        ui.horizontal_wrapped(|ui| {
            for (kind, label) in [
                (RelationshipType::ParentChild, "Biological"),
                (RelationshipType::Spouse, "Spouse"),
                (RelationshipType::AdoptiveParent, "Adoptive"),
                (RelationshipType::StepParent, "Step"),
                (RelationshipType::Foster, "Foster"),
                (RelationshipType::Sibling, "Sibling"),
                (RelationshipType::Godparent, "Godparent"),
            ] {
                ui.colored_label(relationship_color(&kind), label);
            }
        });
        if self.show_spatial {
            if center_chart {
                self.spatial.reset();
            }
            if let Some(id) = self
                .spatial
                .show(ui, &g, &names, focal, self.direction, &highlight)
            {
                action = Some(Action::Focus(id));
            }
            return action;
        }
        let card = egui::vec2(200.0, 64.0) * self.zoom;
        let step = egui::vec2(222.0, 110.0) * self.zoom;
        let cols = g.levels.iter().map(Vec::len).max().unwrap_or(1);
        let count: usize = g.levels.iter().map(Vec::len).sum();
        ui.label(format!(
            "{count} individuals / {} recorded connections",
            g.edges.len()
        ));
        ui.label("Relationship colors distinguish recorded link types. Hover a card for details.");
        if count == 1 {
            ui.label("No recorded connections in this view. Unknown relatives are not inferred.");
        }
        egui::ScrollArea::both()
            .id_salt("family_chart")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let w = (cols as f32 * step.x + 24.0).max(ui.available_width());
                let h = (g.levels.len() as f32 * step.y + 24.0).max(220.0);
                let (area, _) = ui.allocate_exact_size(egui::vec2(w, h), egui::Sense::hover());
                let mut rects = HashMap::new();
                for (i, row) in g.levels.iter().enumerate() {
                    let y = if self.direction == Direction::Ancestors {
                        g.levels.len() - 1 - i
                    } else {
                        i
                    };
                    let start =
                        area.center().x - (row.len() as f32 * step.x - step.x + card.x) / 2.0;
                    for (j, id) in row.iter().enumerate() {
                        let pos = egui::pos2(
                            start + j as f32 * step.x,
                            area.top() + 12.0 + y as f32 * step.y,
                        );
                        rects.insert(id.clone(), egui::Rect::from_min_size(pos, card));
                    }
                }
                if center_chart {
                    if let Some(rect) = rects.get(focal) {
                        ui.scroll_to_rect(*rect, Some(egui::Align::Center));
                    }
                }
                let painter = ui.painter_at(area);
                for r in &g.edges {
                    if let (Some(a), Some(b)) = (rects.get(&r.person1_id), rects.get(&r.person2_id))
                    {
                        let color = if highlight.contains(&r.id) {
                            egui::Color32::GOLD
                        } else {
                            relationship_color(&r.rel_type)
                        };
                        painter.add(egui::Shape::line(
                            connector_points(*a, *b),
                            egui::Stroke::new(
                                if highlight.contains(&r.id) {
                                    2.8_f32
                                } else {
                                    1.6_f32
                                },
                                color,
                            ),
                        ));
                    }
                }
                for row in &g.levels {
                    for id in row {
                        let rect = rects[id];
                        let focused = id == focal;
                        let response = super::tracked_control(
                            ui.put(
                                rect,
                                egui::Button::new(
                                    egui::RichText::new(name(id))
                                        .size(14.0 * self.zoom)
                                        .strong(),
                                )
                                .selected(focused)
                                .wrap(),
                            ),
                            &format!("tree:{}", id),
                        );
                        if response.clicked() {
                            action = Some(Action::Focus(id.clone()));
                        }
                        let roles = g
                            .edges
                            .iter()
                            .filter(|r| &r.person1_id == id || &r.person2_id == id)
                            .map(|r| {
                                format!(
                                    "{}: {}",
                                    relation_label(r, id),
                                    name(if &r.person1_id == id {
                                        &r.person2_id
                                    } else {
                                        &r.person1_id
                                    })
                                )
                            })
                            .collect::<Vec<_>>()
                            .join("\n");
                        response.on_hover_text(if roles.is_empty() {
                            name(id).into()
                        } else {
                            roles
                        });
                    }
                }
            });
        action
    }
}

/// Attach connectors to card edges rather than drawing through the labels.
/// Route between rows with a shared horizontal segment; same-row connections
/// use the nearest side edges. This changes presentation, not relationship data.
fn connector_points(a: egui::Rect, b: egui::Rect) -> Vec<egui::Pos2> {
    if (a.center().y - b.center().y).abs() < 1.0 {
        if a.center().x <= b.center().x {
            return vec![a.right_center(), b.left_center()];
        }
        return vec![a.left_center(), b.right_center()];
    }
    let (start, end) = if a.center().y < b.center().y {
        (a.center_bottom(), b.center_top())
    } else {
        (a.center_top(), b.center_bottom())
    };
    let middle = (start.y + end.y) / 2.0;
    vec![
        start,
        egui::pos2(start.x, middle),
        egui::pos2(end.x, middle),
        end,
    ]
}

fn print_tiles(width: usize, height: usize) -> Vec<(usize, usize, usize, usize)> {
    fn offsets(total: usize, span: usize, overlap: usize) -> Vec<usize> {
        if total <= span {
            return vec![0];
        }
        let mut result = vec![0];
        let stride = span - overlap;
        loop {
            let last = *result.last().unwrap();
            if last + span >= total {
                break;
            }
            let next = (last + stride).min(total - span);
            if next <= last {
                break;
            }
            result.push(next);
        }
        result
    }
    let w = width.min(640);
    let h = height.min(800);
    let mut tiles = Vec::new();
    for y in offsets(height, h, 120.min(h.saturating_sub(1))) {
        for x in offsets(width, w, 200.min(w.saturating_sub(1))) {
            tiles.push((x, y, w, h));
        }
    }
    tiles
}
fn export_chart(
    path: &std::path::Path,
    title: &str,
    g: &Graph,
    names: &HashMap<PersonId, String>,
    direction: Direction,
) -> kinforge_core::KinforgeResult<()> {
    use super::print_report::{escape, publish, table};
    use std::fmt::Write as _;
    let name = |id: &PersonId| {
        names
            .get(id)
            .map(String::as_str)
            .unwrap_or("Missing record")
    };
    let cols = g.levels.iter().map(Vec::len).max().unwrap_or(1);
    let width = cols * 200 + 40;
    let height = g.levels.len() * 110 + 40;
    let mut positions = HashMap::new();
    for (i, row) in g.levels.iter().enumerate() {
        let y = if direction == Direction::Ancestors {
            g.levels.len() - 1 - i
        } else {
            i
        };
        let start = (width - row.len() * 200) / 2;
        for (j, id) in row.iter().enumerate() {
            positions.insert(id.clone(), (start + j * 200 + 10, 20 + y * 110));
        }
    }
    let mut body=String::from("<p>Recorded relationships only. Neutral lines show biological parentage; blue lines show other relationship types. The detailed tables preserve full names and explicit relationship types.</p>");
    if g.truncated {
        body.push_str("<p class=\"notice\">This view is limited to 300 individuals. Select a smaller branch or generation depth for additional charts.</p>");
    }
    let mut svg = String::new();
    for r in &g.edges {
        if let (Some(a), Some(b)) = (positions.get(&r.person1_id), positions.get(&r.person2_id)) {
            let stroke = if r.rel_type == RelationshipType::ParentChild {
                "#52636c"
            } else {
                "#317da6"
            };
            let _=write!(svg,"<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"{stroke}\" stroke-width=\"2\"/>",a.0+90,a.1+32,b.0+90,b.1+32);
        }
    }
    for row in &g.levels {
        for id in row {
            let (x, y) = positions[id];
            let n = name(id);
            let mut label: String = n.chars().take(23).collect();
            if n.chars().count() > 23 {
                label.push('…');
            }
            let _=write!(svg,"<g><title>{}</title><rect x=\"{x}\" y=\"{y}\" width=\"180\" height=\"64\" rx=\"8\" fill=\"#e6eff1\" stroke=\"#277b85\"/><text x=\"{}\" y=\"{}\" font-size=\"12\" font-family=\"sans-serif\" text-anchor=\"middle\" fill=\"#182a3a\">{}</text></g>",escape(n),x+90,y+36,escape(&label));
        }
    }
    let tiles = print_tiles(width, height);
    if tiles.len() > 1 {
        body.push_str("<style>.chart-print{display:none}@media print{.chart-overview{display:none}.chart-print{display:block;break-before:page}.chart-print svg{width:100%;height:auto}}</style>");
        let _=write!(body,"<p>Printed chart uses {} overlapping pages. Page labels identify their positions; all full names and connection types follow in tables.</p>",tiles.len());
    }
    let overview_class = if tiles.len() > 1 {
        "chart-overview"
    } else {
        "chart-single"
    };
    let _=write!(body,"<div class=\"{overview_class}\"><svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {width} {height}\" role=\"img\" aria-label=\"Family relationship chart\">{svg}</svg></div>");
    if tiles.len() > 1 {
        for (index, (x, y, w, h)) in tiles.iter().enumerate() {
            let _=write!(body,"<section class=\"chart-print\"><h2>Chart sheet {} of {}</h2><p class=\"muted\">Horizontal offset {x}; vertical offset {y}. Overlap with adjacent sheets preserves connections.</p><svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"{x} {y} {w} {h}\" role=\"img\" aria-label=\"Chart sheet\">{svg}</svg></section>",index+1,tiles.len());
        }
    }
    body.push_str("<h2>People by generation</h2>");
    for (i, row) in g.levels.iter().enumerate() {
        let _ = write!(
            body,
            "<h3>{}</h3>",
            if i == 0 {
                "Focal individual".into()
            } else {
                format!("Distance {i} from focus")
            }
        );
        let rows = row
            .iter()
            .map(|id| vec![name(id).into(), id.as_str()])
            .collect::<Vec<_>>();
        table(&mut body, &["Individual", "Record ID"], &rows);
    }
    body.push_str("<h2>Recorded connections</h2>");
    let rows = g
        .edges
        .iter()
        .map(|r| {
            vec![
                name(&r.person1_id).into(),
                relation_label(r, &r.person1_id).into(),
                name(&r.person2_id).into(),
            ]
        })
        .collect::<Vec<_>>();
    table(
        &mut body,
        &[
            "Person",
            "Relationship of next person to first",
            "Connected person",
        ],
        &rows,
    );
    publish(path, title, &body)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn rel(kind: RelationshipType, a: &Person, b: &Person) -> Relationship {
        Relationship::new(kind, a.id.clone(), b.id.clone())
    }
    #[test]
    fn chart_connectors_attach_to_edges_and_avoid_card_interiors() {
        let a = egui::Rect::from_min_size(egui::pos2(10., 10.), egui::vec2(200., 64.));
        let b = egui::Rect::from_min_size(egui::pos2(250., 120.), egui::vec2(200., 64.));
        let route = connector_points(a, b);
        assert_eq!(route[0], a.center_bottom());
        assert_eq!(*route.last().unwrap(), b.center_top());
        assert_eq!(route[1].y, route[2].y);
        let c = b.translate(egui::vec2(0., -110.));
        assert_eq!(
            connector_points(a, c),
            vec![a.right_center(), c.left_center()]
        );
        assert_eq!(
            connector_points(c, a),
            vec![c.left_center(), a.right_center()]
        );
    }
    #[test]
    fn print_tiles_cover_the_full_chart_and_keep_every_card_whole_on_a_sheet() {
        let tiles = print_tiles(6040, 1030);
        assert!(tiles.len() > 1);
        assert!(tiles.iter().all(|(_, _, w, h)| *w <= 640 && *h <= 800));
        // Overlap is at least one card width and one card height.
        for x in (20..5800).step_by(73) {
            for y in (20..900).step_by(67) {
                assert!(tiles.iter().any(|(tx, ty, w, h)| x >= *tx
                    && y >= *ty
                    && x + 180 <= tx + w
                    && y + 64 <= ty + h));
            }
        }
        assert_eq!(print_tiles(400, 300), vec![(0, 0, 400, 300)]);
    }
    #[test]
    fn shortest_path_preserves_link_types_and_handles_disconnected_people() {
        let people: Vec<_> = (0..5).map(|_| Person::new(Sex::Unknown)).collect();
        let (a, b, c, d, e) = (&people[0], &people[1], &people[2], &people[3], &people[4]);
        let rs = vec![
            rel(RelationshipType::ParentChild, a, b),
            rel(RelationshipType::Spouse, b, c),
            rel(RelationshipType::AdoptiveParent, c, d),
            rel(RelationshipType::Sibling, b, d),
        ];
        let path = shortest_path(&a.id, &d.id, &rs, &people).unwrap();
        assert_eq!(path.len(), 2);
        assert_eq!(path[0].rel_type, RelationshipType::ParentChild);
        assert_eq!(path[1].rel_type, RelationshipType::Sibling);
        assert!(shortest_path(&d.id, &e.id, &rs, &people).is_none());
        assert!(shortest_path(&a.id, &a.id, &rs, &people)
            .unwrap()
            .is_empty());
        let network = graph(&b.id, &rs, &people, Direction::Extended, 3);
        assert_eq!(network.levels.iter().map(Vec::len).sum::<usize>(), 4);
        assert_eq!(network.edges.len(), 4);
    }

    #[test]
    fn pedigree_collapse_preserves_both_paths_without_duplicating_identity() {
        let people: Vec<_> = (0..4).map(|_| Person::new(Sex::Unknown)).collect();
        let (a, b, c, d) = (&people[0], &people[1], &people[2], &people[3]);
        let rs = vec![
            rel(RelationshipType::ParentChild, a, b),
            rel(RelationshipType::ParentChild, a, c),
            rel(RelationshipType::ParentChild, b, d),
            rel(RelationshipType::ParentChild, c, d),
        ];
        let g = graph(&d.id, &rs, &people, Direction::Ancestors, 4);
        assert_eq!(
            g.levels.iter().map(Vec::len).collect::<Vec<_>>(),
            vec![1, 2, 1]
        );
        assert_eq!(g.edges.len(), 4);
        let g = graph(&a.id, &rs, &people, Direction::Descendants, 4);
        assert_eq!(
            g.levels.iter().map(Vec::len).collect::<Vec<_>>(),
            vec![1, 2, 1]
        );
        assert_eq!(g.edges.len(), 4);
    }

    #[test]
    fn spouse_and_godparent_are_not_biological_ancestors() {
        let people: Vec<_> = (0..4).map(|_| Person::new(Sex::Unknown)).collect();
        let (a, b, c, d) = (&people[0], &people[1], &people[2], &people[3]);
        let rs = vec![
            rel(RelationshipType::Spouse, a, b),
            rel(RelationshipType::Godparent, c, b),
            rel(RelationshipType::AdoptiveParent, d, b),
        ];
        assert_eq!(
            graph(&b.id, &rs, &people, Direction::Family, 4).edges.len(),
            3
        );
        let g = graph(&b.id, &rs, &people, Direction::Ancestors, 4);
        assert_eq!(g.levels[1], vec![d.id.clone()]);
        assert_eq!(g.edges[0].rel_type, RelationshipType::AdoptiveParent);
        assert_eq!(relation_label(&g.edges[0], &b.id), "Adoptive parent");
    }

    #[test]
    fn large_families_are_bounded_and_edges_never_reference_hidden_nodes() {
        let people: Vec<_> = (0..350).map(|_| Person::new(Sex::Unknown)).collect();
        let root = &people[0];
        let rs: Vec<_> = people
            .iter()
            .skip(1)
            .map(|p| rel(RelationshipType::ParentChild, root, p))
            .collect();
        let g = graph(&root.id, &rs, &people, Direction::Descendants, 8);
        assert!(g.truncated);
        assert_eq!(g.levels.iter().map(Vec::len).sum::<usize>(), MAX_NODES);
        assert_eq!(g.edges.len(), MAX_NODES - 1);
    }
}
