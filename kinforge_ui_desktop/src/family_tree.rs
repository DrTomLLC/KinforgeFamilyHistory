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
    all_connected: bool,
    focus_history: Vec<PersonId>,
    display_budget: usize,
    pub zoom: f32,
    export_path: String,
    export_status: String,
    last_focal: Option<PersonId>,
    last_chart_scope: Option<(Direction, usize, bool, bool)>,
    biological_only: bool,
    spatial: spatial_tree::Spatial,
    show_spatial: bool,
    show_pedigree: bool,
    path_target: Option<PersonId>,
    path_search: String,
    path_open: bool,
    export_open: bool,
    legend_open: bool,
}

impl Default for Tree {
    fn default() -> Self {
        Self {
            direction: Direction::Family,
            depth: 4,
            all_connected: true,
            focus_history: Vec::new(),
            display_budget: MAX_NODES,
            zoom: 1.0,
            export_path: String::new(),
            export_status: String::new(),
            last_focal: None,
            last_chart_scope: None,
            biological_only: false,
            spatial: spatial_tree::Spatial::default(),
            show_spatial: true,
            show_pedigree: false,
            path_target: None,
            path_search: String::new(),
            path_open: false,
            export_open: false,
            legend_open: false,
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

#[cfg(test)]
fn graph(
    root: &PersonId,
    relationships: &[Relationship],
    people: &[Person],
    direction: Direction,
    depth: usize,
) -> Graph {
    graph_with_budget(root, relationships, people, direction, depth, MAX_NODES)
}

fn graph_with_budget(
    root: &PersonId,
    relationships: &[Relationship],
    people: &[Person],
    direction: Direction,
    depth: usize,
    budget: usize,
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
    // Unbounded traversal is still cycle-safe and respects the display budget.
    let depth = depth.max(1);
    let direct: Vec<_> = adjacency.get(root).into_iter().flatten().copied().collect();
    let mut levels = vec![vec![root.clone()]];
    let mut seen = HashSet::from([root.clone()]);
    let mut queue = VecDeque::from([(root.clone(), 0usize)]);
    let mut used = HashSet::new();
    let mut edges = Vec::new();
    let mut truncated = false;
    while let Some((id, level)) = queue.pop_front() {
        if level
            >= if direction == Direction::Family {
                2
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
                    Direction::Family if level == 0 => true,
                    Direction::Family => {
                        // Shared parents, other parents of children, and children
                        // of recorded partners. Preserve actual edges, not guesses.
                        direct.iter().any(|link| {
                            (parental(&link.rel_type)
                                && link.person1_id == id
                                && &link.person2_id == root
                                && parental(&r.rel_type)
                                && forward)
                                || (parental(&link.rel_type)
                                    && &link.person1_id == root
                                    && link.person2_id == id
                                    && parental(&r.rel_type)
                                    && !forward)
                                || (link.rel_type == RelationshipType::Spouse
                                    && (link.person1_id == id || link.person2_id == id)
                                    && parental(&r.rel_type)
                                    && forward)
                        })
                    }
                    Direction::Extended => true,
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
                if seen.len() >= budget.max(1) {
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
    // A depth or node budget controls which people are visible, not which
    // recorded links between those people survive. This also preserves
    // uneven-depth pedigree collapse at the boundary of the chart.
    for r in relationships {
        let eligible = match direction {
            Direction::Family | Direction::Extended => true,
            Direction::Ancestors | Direction::Descendants => parental(&r.rel_type),
        };
        if eligible
            && seen.contains(&r.person1_id)
            && seen.contains(&r.person2_id)
            && used.insert(r.id.clone())
        {
            edges.push(r.clone());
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

/// A generation is a layout coordinate, not proof. A conflicting recorded
/// path is detected instead of silently declaring all constraints consistent.
fn relative_generations(g: &Graph) -> (HashMap<PersonId, i32>, usize) {
    let Some(root) = g.levels.first().and_then(|r| r.first()) else {
        return (HashMap::new(), 0);
    };
    let mut adjacency: HashMap<PersonId, Vec<(PersonId, i32)>> = HashMap::new();
    for r in &g.edges {
        let delta = if parental(&r.rel_type) {
            1
        } else if matches!(
            r.rel_type,
            RelationshipType::Spouse | RelationshipType::Sibling | RelationshipType::HalfSibling
        ) {
            0
        } else {
            continue;
        };
        adjacency
            .entry(r.person1_id.clone())
            .or_default()
            .push((r.person2_id.clone(), delta));
        adjacency
            .entry(r.person2_id.clone())
            .or_default()
            .push((r.person1_id.clone(), -delta));
    }
    for links in adjacency.values_mut() {
        links.sort_by_key(|(id, delta)| (id.as_str(), *delta));
    }
    let mut positions = HashMap::from([(root.clone(), 0)]);
    let mut queue = VecDeque::from([root.clone()]);
    while let Some(id) = queue.pop_front() {
        let current = positions[&id];
        for (other, delta) in adjacency.get(&id).into_iter().flatten() {
            if !positions.contains_key(other) {
                positions.insert(other.clone(), current + delta);
                queue.push_back(other.clone());
            }
        }
    }
    let conflicts = g
        .edges
        .iter()
        .filter(|r| {
            let delta = if parental(&r.rel_type) {
                1
            } else if matches!(
                r.rel_type,
                RelationshipType::Spouse
                    | RelationshipType::Sibling
                    | RelationshipType::HalfSibling
            ) {
                0
            } else {
                return false;
            };
            match (positions.get(&r.person1_id), positions.get(&r.person2_id)) {
                (Some(a), Some(b)) => *b - *a != delta,
                _ => false,
            }
        })
        .count();
    (positions, conflicts)
}

/// Presentation rows preserve recorded identities and connections.
fn chart_rows(g: &Graph, direction: Direction) -> Vec<(String, Vec<PersonId>)> {
    if direction == Direction::Extended {
        let (generation, _) = relative_generations(g);
        let mut bands = std::collections::BTreeMap::<i32, Vec<PersonId>>::new();
        let mut unknown = Vec::new();
        for id in g.levels.iter().flatten() {
            if let Some(level) = generation.get(id) {
                bands.entry(*level).or_default().push(id.clone());
            } else {
                unknown.push(id.clone());
            }
        }
        let mut rows: Vec<_> = bands
            .into_iter()
            .map(|(level, ids)| {
                let label = match level.cmp(&0) {
                    std::cmp::Ordering::Less => format!("{} generation(s) above focus", -level),
                    std::cmp::Ordering::Equal => "Focal generation".to_owned(),
                    std::cmp::Ordering::Greater => format!("{level} generation(s) below focus"),
                };
                (label, ids)
            })
            .collect();
        if !unknown.is_empty() {
            rows.push(("Other connected relationships".into(), unknown));
        }
        return rows;
    }
    if direction != Direction::Family {
        let mut rows: Vec<_> = g
            .levels
            .iter()
            .enumerate()
            .map(|(i, row)| {
                let label = if i == 0 {
                    "Selected individual".into()
                } else if direction == Direction::Extended {
                    format!("Link distance {i}")
                } else {
                    format!("Generation {i}")
                };
                (label, row.clone())
            })
            .collect();
        if direction == Direction::Ancestors {
            rows.reverse();
        }
        return rows;
    }
    let Some(focal) = g.levels.first().and_then(|row| row.first()) else {
        return Vec::new();
    };
    let mut parents = Vec::new();
    let mut household = vec![focal.clone()];
    let mut children = Vec::new();
    let mut siblings = Vec::new();
    let mut connected = Vec::new();
    let mut others = Vec::new();
    for id in g.levels.iter().flatten().filter(|id| *id != focal) {
        let parent = g
            .edges
            .iter()
            .any(|r| parental(&r.rel_type) && r.person1_id == *id && r.person2_id == *focal);
        let child = g
            .edges
            .iter()
            .any(|r| parental(&r.rel_type) && r.person2_id == *id && r.person1_id == *focal);
        let spouse = g.edges.iter().any(|r| {
            r.rel_type == RelationshipType::Spouse
                && ((r.person1_id == *id && r.person2_id == *focal)
                    || (r.person2_id == *id && r.person1_id == *focal))
        });
        if parent && !child {
            parents.push(id.clone());
        } else if child && !parent {
            children.push(id.clone());
        } else if spouse && !parent && !child {
            household.push(id.clone());
        } else {
            let shared_parent = g.edges.iter().any(|a| {
                parental(&a.rel_type)
                    && a.person2_id == *focal
                    && g.edges.iter().any(|b| {
                        parental(&b.rel_type) && b.person1_id == a.person1_id && b.person2_id == *id
                    })
            });
            let direct_sibling = g.edges.iter().any(|r| {
                matches!(
                    r.rel_type,
                    RelationshipType::Sibling | RelationshipType::HalfSibling
                ) && ((r.person1_id == *focal && r.person2_id == *id)
                    || (r.person2_id == *focal && r.person1_id == *id))
            });
            let direct = g.edges.iter().any(|r| {
                (r.person1_id == *focal && r.person2_id == *id)
                    || (r.person2_id == *focal && r.person1_id == *id)
            });
            if direct_sibling || shared_parent {
                siblings.push(id.clone());
            } else if !direct {
                connected.push(id.clone());
            } else {
                others.push(id.clone());
            }
        }
    }
    [
        ("Parents", parents),
        ("Individual and recorded spouses", household),
        ("Siblings / shared recorded parents", siblings),
        ("Children", children),
        ("Other parents of children / partner's children", connected),
        ("Other recorded relationships", others),
    ]
    .into_iter()
    .filter(|(_, row)| !row.is_empty())
    .map(|(label, row)| (label.to_owned(), row))
    .collect()
}
/// Preserve date precision; don't choose between competing dates.
pub(super) fn vital_labels(events: &[Event]) -> HashMap<PersonId, String> {
    let mut dates: HashMap<PersonId, (Vec<String>, Vec<String>)> = HashMap::new();
    for event in events {
        let Some(date) = event.date.as_ref() else {
            continue;
        };
        let pair = dates.entry(event.person_id.clone()).or_default();
        let list = match event.event_type {
            EventType::Birth => &mut pair.0,
            EventType::Death => &mut pair.1,
            _ => continue,
        };
        let value = date.to_string();
        if !list.contains(&value) {
            list.push(value);
        }
    }
    dates
        .into_iter()
        .filter_map(|(id, (birth, death))| {
            let label = |values: Vec<String>, prefix: &str| match values.len() {
                0 => None,
                1 => Some(format!("{prefix} {}", values[0])),
                _ => Some(format!("{prefix} multiple dates")),
            };
            let parts = [label(birth, "Born"), label(death, "Died")]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>();
            (!parts.is_empty()).then(|| (id, parts.join("  |  ")))
        })
        .collect()
}
fn evidence_counts(claims: &[EvidenceClaim]) -> HashMap<PersonId, (usize, usize)> {
    let mut counts = HashMap::new();
    for claim in claims {
        let entry = counts.entry(claim.person_id.clone()).or_insert((0, 0));
        entry.0 += 1;
        entry.1 += usize::from(claim.status == ClaimStatus::Unresolved);
    }
    counts
}
fn initials(name: &str) -> String {
    name.split_whitespace()
        .filter_map(|word| word.chars().next())
        .take(2)
        .flat_map(char::to_uppercase)
        .collect()
}

pub(crate) enum Action {
    Focus(PersonId),
    Profile(PersonId),
}
impl Tree {
    #[cfg(test)]
    pub(crate) fn panel_visibility(&self) -> (bool, bool, bool) {
        (self.path_open, self.export_open, self.legend_open)
    }
    #[cfg(feature = "native-qa")]
    #[allow(dead_code)]
    pub(crate) fn qa_panels(&mut self, path: bool, export: bool, legend: bool, camera: bool) {
        self.path_open = path;
        self.export_open = export;
        self.legend_open = legend;
        self.spatial.qa_camera(camera);
    }
    pub(crate) fn invalidate_portraits(&mut self) {
        self.spatial.invalidate_portraits();
    }
    pub(crate) fn open_chart(&mut self) {
        self.show_spatial = false;
        self.show_pedigree = false;
    }
    pub(crate) fn open_spatial(&mut self) {
        self.show_spatial = true;
        self.show_pedigree = false;
    }
    pub(crate) fn show(
        &mut self,
        ui: &mut egui::Ui,
        people: &[Person],
        relationships: &[Relationship],
        events: &[Event],
        focal: &PersonId,
        app: Option<&kinforge_app::Application>,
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
        let focus_changed = self.last_focal.as_ref() != Some(focal);
        let mut center_chart = focus_changed;
        if center_chart {
            if let Some(previous) = self.last_focal.take() {
                self.focus_history.push(previous);
                if self.focus_history.len() > 128 {
                    self.focus_history.remove(0);
                }
            }
        }
        self.last_focal = Some(focal.clone());
        ui.horizontal_wrapped(|ui| {
            // The focal picker directly above already identifies the individual.
            self.focus_history
                .retain(|id| names.contains_key(id) && id != focal);
            if ui
                .add_enabled(!self.focus_history.is_empty(), egui::Button::new("Back"))
                .clicked()
            {
                if let Some(id) = self.focus_history.pop() {
                    self.last_focal = None;
                    action = Some(Action::Focus(id));
                }
            }
            if crate::tracked_control(
                ui.selectable_label(self.path_open, "Relationship path"),
                "tree:path",
            )
            .clicked()
            {
                self.path_open = !self.path_open;
            }
            if crate::tracked_control(
                ui.selectable_label(self.export_open, "Export"),
                "tree:export",
            )
            .clicked()
            {
                self.export_open = !self.export_open;
            }
            if crate::tracked_control(
                ui.selectable_label(self.legend_open, "Legend"),
                "tree:legend",
            )
            .clicked()
            {
                self.legend_open = !self.legend_open;
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.direction, Direction::Family, "Immediate family");
            ui.selectable_value(&mut self.direction, Direction::Extended, "Extended");
            ui.selectable_value(&mut self.direction, Direction::Ancestors, "Ancestors");
            ui.selectable_value(&mut self.direction, Direction::Descendants, "Descendants");
            if self.direction == Direction::Extended {
                ui.checkbox(&mut self.all_connected, "All connected");
            }
            if self.direction != Direction::Family
                && !(self.direction == Direction::Extended && self.all_connected)
            {
                let label = if self.direction == Direction::Extended {
                    "Link distance"
                } else {
                    "Generations"
                };
                ui.add(egui::Slider::new(&mut self.depth, 1..=32).text(label));
            }
            if !self.show_spatial {
                ui.add(
                    egui::DragValue::new(&mut self.zoom)
                        .range(0.6..=1.6)
                        .speed(0.01)
                        .fixed_decimals(2)
                        .prefix("Zoom "),
                );
                if ui.button("1:1").on_hover_text("Reset zoom").clicked() {
                    self.zoom = 1.0;
                }
            }
            if ui.button("Recenter").clicked() {
                center_chart = true;
            }
            if super::tracked_action(ui, "Open profile").clicked() {
                action = Some(Action::Profile(focal.clone()));
            }
        });
        ui.horizontal_wrapped(|ui| {
            if crate::tracked_control(
                ui.selectable_label(!self.show_spatial && !self.show_pedigree, "2D chart"),
                "tree:chart",
            )
            .clicked()
            {
                self.open_chart();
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
                .selectable_label(self.show_spatial, "3D family space")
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
                self.last_chart_scope = None;
                self.depth = self.depth.clamp(1, 5);
                if let Some(id) =
                    pedigree::show(ui, focal, people, relationships, self.depth, self.zoom)
                {
                    action = Some(Action::Focus(id));
                }
                return action;
            }
        }
        let tool_bounds = ui.available_rect_before_wrap();
        if self.path_open {
            let mut open = self.path_open;
            egui::Window::new("Explore relationship path").id(egui::Id::new("tree_path_window")).default_pos(tool_bounds.min + egui::vec2(12., 12.)).constrain_to(tool_bounds).open(&mut open).default_width(410.).max_height(380.).vscroll(true).show(ui.ctx(),|ui|{
            ui.label("Find the shortest chain of recorded links. This is not a genetic relatedness calculation.");
            ui.horizontal_wrapped(|ui|{
                ui.add(egui::TextEdit::singleline(&mut self.path_search).hint_text("Search destination").desired_width(150.0));
                let query=RecordedNameSearch::new(&self.path_search);
                let title=self.path_target.as_ref().map(&name).unwrap_or("Choose destination");
                egui::ComboBox::from_id_salt("path_destination").selected_text(title).show_ui(ui,|ui|{
                    ui.selectable_value(&mut self.path_target,None,"None");
                    for p in people.iter().filter(|p|query.is_empty() || p.names.iter().any(|n|query.matches(n))){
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
                            current=next.clone();
                        }
                        ui.label("Gold highlights indicate path links visible in the selected chart.");
                    }
                    None=>{ui.label("No recorded connection found.");}
                }
            }
        });
            self.path_open = open;
        }
        let highlight: HashSet<_> = self
            .path_target
            .as_ref()
            .and_then(|target| shortest_path(focal, target, relationships, people))
            .unwrap_or_default()
            .into_iter()
            .map(|edge| edge.id.clone())
            .collect();
        if !self.show_spatial {
            ui.small("Click a card to focus; double-click to open profile.")
                .on_hover_text("Scroll to pan the chart.");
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
        let depth = if self.direction == Direction::Extended && self.all_connected {
            usize::MAX
        } else {
            self.depth
        };
        let budget = if self.show_spatial {
            self.display_budget
        } else {
            people.len()
        };
        let g = graph_with_budget(focal, records, people, self.direction, depth, budget);
        let visible = g.levels.iter().map(Vec::len).sum::<usize>();
        if self.direction == Direction::Extended {
            let (_, conflicts) = relative_generations(&g);
            if conflicts > 0 {
                ui.colored_label(ui.visuals().warn_fg_color, format!("{conflicts} inconsistent generation constraints; layout follows one recorded path. Review relationship evidence."));
            }
        }
        ui.label(format!(
            "{visible} of {} library individuals | {} recorded links",
            people.len(),
            g.edges.len()
        ));

        if g.truncated {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    format!(
                        "Spatial detail budget: {budget} people. More relatives are available."
                    ),
                );
                if ui.button("Show more").clicked() {
                    self.display_budget = self
                        .display_budget
                        .saturating_add(MAX_NODES)
                        .min(people.len());
                    ui.ctx().request_repaint();
                }
                if ui.button("Show complete 2D chart").clicked() {
                    self.show_spatial = false;
                    self.show_pedigree = false;
                    ui.ctx().request_repaint();
                }
            });
        }
        if self.export_open {
            let mut open = self.export_open;
            egui::Window::new("Print / export this chart")
                .id(egui::Id::new("tree_export_window"))
                .default_pos(tool_bounds.min + egui::vec2(12., 12.))
                .constrain_to(tool_bounds)
                .open(&mut open)
                .default_width(420.)
                .max_height(280.)
                .vscroll(true)
                .show(ui.ctx(), |ui| {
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
            self.export_open = open;
        }
        if self.legend_open {
            let mut open = self.legend_open;
            egui::Window::new("Relationship legend")
                .id(egui::Id::new("tree_legend_window"))
                .default_pos(tool_bounds.min + egui::vec2(12., 12.))
                .constrain_to(tool_bounds)
                .open(&mut open)
                .default_width(320.)
                .show(ui.ctx(), |ui| {
                    ui.horizontal_wrapped(|ui| {
                        for (kind, label) in [
                            (RelationshipType::ParentChild, "Biological"),
                            (RelationshipType::Spouse, "Spouse"),
                            (RelationshipType::AdoptiveParent, "Adoptive"),
                            (RelationshipType::StepParent, "Step"),
                            (RelationshipType::Foster, "Foster"),
                            (RelationshipType::Sibling, "Sibling"),
                            (RelationshipType::HalfSibling, "Half sibling"),
                            (RelationshipType::Godparent, "Godparent"),
                        ] {
                            ui.colored_label(relationship_color(&kind), label);
                        }
                    });
                    ui.separator();
                    ui.small("In 3D, solid links show biological parent-child, spouse and full-sibling relationships. Segmented links show adoptive, step, foster, godparent and half-sibling relationships.");
                    ui.small("Gold links identify the selected recorded relationship path. Link patterns describe recorded relationship types, not evidentiary certainty.");
                });
            self.legend_open = open;
        }
        let claims = app.map(|a| a.list_claims()).transpose();
        let evidence = match claims {
            Ok(Some(claims)) => evidence_counts(&claims),
            Ok(None) => HashMap::new(),
            Err(error) => {
                ui.colored_label(
                    ui.visuals().error_fg_color,
                    format!("Evidence unavailable: {error}"),
                );
                HashMap::new()
            }
        };
        if self.show_spatial {
            self.last_chart_scope = None;
            if center_chart {
                self.spatial.reset();
            }
            if let Some(id) = self.spatial.show(
                ui,
                &g,
                &names,
                &vital_labels(events),
                &evidence,
                focal,
                self.direction,
                &highlight,
                app,
            ) {
                action = Some(Action::Focus(id));
            }
            return action;
        }
        let scope = (
            self.direction,
            depth,
            self.all_connected,
            self.biological_only,
        );
        center_chart |= self.last_chart_scope != Some(scope);
        self.last_chart_scope = Some(scope);
        let mut rows = chart_rows(&g, self.direction);
        let vitals = vital_labels(events);
        let available = ui.available_width();
        let compact = self.direction == Direction::Family;
        let desired = 296.0 * self.zoom;
        let columns = ((available - 52.) / (desired.min(260. * self.zoom) + 14.))
            .floor()
            .max(1.) as usize;
        let card_width = if compact {
            desired.min(((available - 52.) / columns as f32 - 14.).max(230. * self.zoom))
        } else {
            desired
        };
        if compact {
            rows = rows
                .into_iter()
                .flat_map(|(label, row)| {
                    row.chunks(columns)
                        .enumerate()
                        .map(|(i, chunk)| {
                            (
                                if i == 0 {
                                    label.clone()
                                } else {
                                    format!("{label} - continued")
                                },
                                chunk.to_vec(),
                            )
                        })
                        .collect::<Vec<_>>()
                })
                .collect();
        }
        let z = self.zoom;
        let primary = crate::desktop_style::tone(ui, [224, 237, 242], [23, 46, 57]);
        let secondary = crate::desktop_style::tone(ui, [170, 196, 209], [71, 95, 104]);
        let text_width = (card_width - 86. * z).max(40.);
        let mut card_text = HashMap::new();
        let mut card_height: f32 = 110. * z;
        for id in rows.iter().flat_map(|(_, row)| row) {
            let name_text = ui.painter().layout(
                name(id).to_owned(),
                egui::FontId::proportional(16. * z),
                primary,
                text_width,
            );
            let dates = vitals
                .get(id)
                .map(String::as_str)
                .unwrap_or("Vital dates not recorded");
            let counts = evidence.get(id).copied().unwrap_or_default();
            let details = if counts.0 > 0 {
                format!("{dates}\n{} claims / {} unresolved", counts.0, counts.1)
            } else {
                dates.to_owned()
            };
            let detail_text = ui.painter().layout(
                details,
                egui::FontId::proportional(12.5 * z),
                secondary,
                text_width,
            );
            card_height = card_height.max(name_text.size().y + detail_text.size().y + 32. * z);
            card_text.insert(id.clone(), (name_text, detail_text));
        }
        let card = egui::vec2(card_width, card_height);

        let step = egui::vec2(card.x + 14., card.y + 42.);
        let cols = rows.iter().map(|(_, row)| row.len()).max().unwrap_or(1);
        let count: usize = rows.iter().map(|(_, row)| row.len()).sum();
        if count == 1 {
            ui.small("No recorded relatives in this scope.");
        }
        let viewport = ui.available_size();
        let w = (cols as f32 * step.x + 38.0).max(viewport.x);
        let h = (rows.len() as f32 * step.y + 20.0).max(viewport.y);
        let mut scroll = egui::ScrollArea::both()
            .id_salt(("family_chart", compact))
            .auto_shrink([false, false])
            .animated(false);
        if center_chart {
            if let Some((i, j, n)) = rows.iter().enumerate().find_map(|(i, (_, row))| {
                row.iter()
                    .position(|id| id == focal)
                    .map(|j| (i, j, row.len()))
            }) {
                let center = egui::vec2(
                    w / 2. + (j as f32 - (n as f32 - 1.) / 2.) * step.x,
                    39. + i as f32 * step.y + card.y / 2.,
                );
                // Apply both axes before painting, independent of the previous
                // scope's persisted offset or animation timing.
                scroll = scroll.scroll_offset((center - viewport / 2.).max(egui::Vec2::ZERO));
            }
        }
        scroll.show(ui, |ui| {
            let (area, _) = ui.allocate_exact_size(egui::vec2(w, h), egui::Sense::hover());
            let painter = ui.painter_at(area);
            painter.rect_filled(
                area,
                5.0,
                crate::desktop_style::tone(ui, [17, 27, 36], [237, 240, 240]),
            );
            let mut rects = HashMap::new();
            let mut row_index = HashMap::new();
            for (i, (label, row)) in rows.iter().enumerate() {
                let top = area.top() + 10. + i as f32 * step.y;
                let band = egui::Rect::from_min_size(
                    egui::pos2(area.left() + 6., top),
                    egui::vec2(w - 12., step.y - 6.),
                );
                if i % 2 == 0 {
                    painter.rect_filled(
                        band,
                        7.0,
                        crate::desktop_style::tone(ui, [24, 38, 48], [229, 233, 233]),
                    );
                }
                painter.text(
                    band.left_top() + egui::vec2(21., 7.),
                    egui::Align2::LEFT_TOP,
                    label,
                    egui::FontId::proportional(12.0),
                    secondary,
                );
                let start = area.center().x - (row.len() as f32 * step.x - step.x + card.x) / 2.;
                for (j, id) in row.iter().enumerate() {
                    row_index.insert(id.clone(), i);
                    rects.insert(
                        id.clone(),
                        egui::Rect::from_min_size(
                            egui::pos2(start + j as f32 * step.x, top + 29.),
                            card,
                        ),
                    );
                }
            }
            if let Some(app) = app {
                let visible: Vec<_> = rows
                    .iter()
                    .flat_map(|(_, row)| row)
                    .filter(|id| ui.is_rect_visible(rects[*id]))
                    .collect();
                self.spatial.load_photos_for_ids(&visible, app, ui.ctx());
            }
            let painter = ui.painter_at(area);
            for r in &g.edges {
                if let (Some(a), Some(b)) = (rects.get(&r.person1_id), rects.get(&r.person2_id)) {
                    if !ui.clip_rect().intersects(a.union(*b).expand(20.)) {
                        continue;
                    }
                    let color = if highlight.contains(&r.id) {
                        egui::Color32::from_rgb(175, 105, 18)
                    } else {
                        let [r, g, b, _] = relationship_color(&r.rel_type).to_array();
                        egui::Color32::from_rgb(
                            (r as f32 * 0.62) as u8,
                            (g as f32 * 0.62) as u8,
                            (b as f32 * 0.62) as u8,
                        )
                    };
                    painter.add(egui::Shape::line(
                        if compact
                            && row_index[&r.person1_id].abs_diff(row_index[&r.person2_id]) > 1
                        {
                            let (start, end) = if a.center().y < b.center().y {
                                (a.center_bottom(), b.center_top())
                            } else {
                                (b.center_bottom(), a.center_top())
                            };
                            let gutter = area.left() + 16.;
                            vec![
                                start,
                                egui::pos2(start.x, start.y + 8.),
                                egui::pos2(gutter, start.y + 8.),
                                egui::pos2(gutter, end.y - 8.),
                                egui::pos2(end.x, end.y - 8.),
                                end,
                            ]
                        } else {
                            connector_points(*a, *b)
                        },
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
            for (_, row) in &rows {
                for id in row {
                    let rect = rects[id];
                    if !ui.is_rect_visible(rect) {
                        continue;
                    }
                    let focused = id == focal;
                    let response = super::tracked_control(
                        ui.interact(
                            rect,
                            ui.id().with(("family-person", id.as_str())),
                            egui::Sense::click(),
                        ),
                        &format!("tree:{}", id),
                    );
                    if response.clicked() {
                        action = Some(Action::Focus(id.clone()));
                    }
                    if response.double_clicked() {
                        action = Some(Action::Profile(id.clone()));
                    }
                    let accent = if focused {
                        egui::Color32::from_rgb(16, 115, 123)
                    } else {
                        egui::Color32::from_rgb(165, 183, 188)
                    };
                    let fill = if focused {
                        crate::desktop_style::tone(ui, [33, 65, 76], [219, 240, 238])
                    } else if response.hovered() {
                        crate::desktop_style::tone(ui, [41, 57, 69], [230, 244, 245])
                    } else {
                        crate::desktop_style::tone(ui, [30, 44, 55], [255, 255, 255])
                    };
                    painter.rect(
                        rect,
                        8.,
                        fill,
                        egui::Stroke::new(if focused { 2.0_f32 } else { 1.0_f32 }, accent),
                        egui::StrokeKind::Inside,
                    );
                    let clipped = painter.with_clip_rect(rect.shrink(5.));
                    let z = self.zoom;
                    let avatar = rect.left_top() + egui::vec2(39. * z, 45. * z);
                    if let Some(texture) = self.spatial.photo_texture(id) {
                        clipped.image(
                            texture,
                            egui::Rect::from_center_size(avatar, egui::vec2(62. * z, 62. * z)),
                            egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                            egui::Color32::WHITE,
                        );
                    } else {
                        clipped.circle_filled(
                            avatar,
                            25. * z,
                            egui::Color32::from_rgb(48, 104, 113),
                        );
                        clipped.text(
                            avatar,
                            egui::Align2::CENTER_CENTER,
                            initials(name(id)),
                            egui::FontId::proportional(17. * z),
                            egui::Color32::WHITE,
                        );
                    }
                    let (label, detail) = &card_text[id];
                    let origin = rect.left_top() + egui::vec2(78. * z, 12. * z);
                    clipped.galley(origin, label.clone(), primary);
                    clipped.galley(
                        origin + egui::vec2(0., label.size().y + 6. * z),
                        detail.clone(),
                        secondary,
                    );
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
    let rows = chart_rows(g, direction);
    let cols = rows.iter().map(|(_, row)| row.len()).max().unwrap_or(1);
    let width = cols * 200 + 40;
    let height = rows.len() * 110 + 40;
    let mut positions = HashMap::new();
    for (y, (_, row)) in rows.iter().enumerate() {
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
    for (_, row) in &rows {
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
mod presentation_tests {
    use super::*;
    #[test]
    fn immediate_family_groups_parents_spouses_children_and_other_links() {
        let people: Vec<_> = (0..5).map(|_| Person::new(Sex::Unknown)).collect();
        let id = |n: usize| people[n].id.clone();
        let edge = |kind, a, b| Relationship::new(kind, id(a), id(b));
        let links = vec![
            edge(RelationshipType::ParentChild, 1, 0),
            edge(RelationshipType::Spouse, 0, 2),
            edge(RelationshipType::ParentChild, 0, 3),
            edge(RelationshipType::Sibling, 0, 4),
        ];
        let g = graph(&id(0), &links, &people, Direction::Family, 1);
        let rows = chart_rows(&g, Direction::Family);
        assert_eq!(
            rows.iter()
                .map(|(label, _)| label.as_str())
                .collect::<Vec<_>>(),
            vec![
                "Parents",
                "Individual and recorded spouses",
                "Siblings / shared recorded parents",
                "Children"
            ]
        );
        assert_eq!(rows[0].1, vec![id(1)]);
        assert_eq!(rows[1].1, vec![id(0), id(2)]);
        assert_eq!(rows[2].1, vec![id(4)]);
        assert_eq!(rows[3].1, vec![id(3)]);
        assert_eq!(
            rows.iter()
                .flat_map(|(_, r)| r)
                .collect::<HashSet<_>>()
                .len(),
            5
        );
    }
    #[test]
    fn immediate_family_includes_indirect_relatives_without_inventing_edges() {
        let people: Vec<_> = (0..9).map(|_| Person::new(Sex::Unknown)).collect();
        let id = |n: usize| people[n].id.clone();
        let edge = |a, b| Relationship::new(RelationshipType::ParentChild, id(a), id(b));
        let links = vec![
            edge(1, 0),
            edge(1, 2),
            edge(0, 3),
            edge(4, 3),
            Relationship::new(RelationshipType::Spouse, id(0), id(5)),
            edge(5, 6),
            edge(7, 2),
        ];
        let g = graph(&id(0), &links, &people, Direction::Family, 1);
        let seen: HashSet<_> = g.levels.iter().flatten().cloned().collect();
        assert_eq!(seen, (0..7).map(id).collect());
        assert_eq!(g.edges.len(), 6);
        assert!(!g
            .edges
            .iter()
            .any(|r| r.rel_type == RelationshipType::Sibling));
        let rows = chart_rows(&g, Direction::Family);
        assert!(rows
            .iter()
            .any(|(label, row)| label.starts_with("Siblings") && row == &vec![id(2)]));
        assert!(rows
            .iter()
            .any(|(label, row)| label.starts_with("Other parents")
                && row.len() == 2
                && row.contains(&id(4))
                && row.contains(&id(6))));
    }

    #[test]
    fn all_connected_traverses_beyond_eight_links_and_excludes_unconnected() {
        let people: Vec<_> = (0..22).map(|_| Person::new(Sex::Unknown)).collect();
        let links: Vec<_> = (0..19)
            .map(|n| {
                Relationship::new(
                    RelationshipType::ParentChild,
                    people[n].id.clone(),
                    people[n + 1].id.clone(),
                )
            })
            .collect();
        let g = graph(
            &people[0].id,
            &links,
            &people,
            Direction::Extended,
            usize::MAX,
        );
        assert_eq!(g.levels.iter().map(Vec::len).sum::<usize>(), 20);
        assert_eq!(g.edges.len(), 19);
        assert!(!g.truncated);
        assert_eq!(
            graph(&people[0].id, &links, &people, Direction::Extended, 8)
                .levels
                .len(),
            9
        );
    }

    #[test]
    fn generation_rows_and_evidence_counts_preserve_uncertainty() {
        let people: Vec<_> = (0..6).map(|_| Person::new(Sex::Unknown)).collect();
        let id = |i: usize| people[i].id.clone();
        let links = vec![
            Relationship::new(RelationshipType::ParentChild, id(1), id(0)),
            Relationship::new(RelationshipType::ParentChild, id(0), id(2)),
            Relationship::new(RelationshipType::Spouse, id(0), id(3)),
            Relationship::new(RelationshipType::Godparent, id(4), id(0)),
        ];
        let g = graph(&id(0), &links, &people, Direction::Extended, usize::MAX);
        let (levels, conflicts) = relative_generations(&g);
        assert_eq!(conflicts, 0);
        assert_eq!(levels[&id(1)], -1);
        assert_eq!(levels[&id(2)], 1);
        assert_eq!(levels[&id(3)], 0);
        assert!(!levels.contains_key(&id(4)));
        let rows = chart_rows(&g, Direction::Extended);
        assert_eq!(rows[0].1, vec![id(1)]);
        assert_eq!(rows.last().unwrap().1, vec![id(4)]);
        let mut conflict = links.clone();
        conflict.push(Relationship::new(
            RelationshipType::ParentChild,
            id(2),
            id(1),
        ));
        let g = graph(&id(0), &conflict, &people, Direction::Extended, usize::MAX);
        assert!(relative_generations(&g).1 > 0);
        let a = EvidenceClaim::new(id(0), SourceId::new());
        let mut b = EvidenceClaim::new(id(0), SourceId::new());
        b.status = ClaimStatus::Supported;
        assert_eq!(evidence_counts(&[a, b])[&id(0)], (2, 1));
    }

    #[test]
    fn vital_labels_preserve_precision_and_flag_competing_recorded_dates() {
        let id = PersonId::new();
        let mut event = Event::new(EventType::Birth, id.clone());
        event.date = Some(EventDate::Verbatim("about 1837".into()));
        let mut second = event.clone();
        second.date = Some(EventDate::Verbatim("1838".into()));
        assert!(vital_labels(&[event.clone()])[&id].contains("about 1837"));
        assert_eq!(vital_labels(&[event, second])[&id], "Born multiple dates");
    }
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
    fn parental_links_at_depth_boundary_are_not_lost() {
        let people: Vec<_> = (0..5).map(|_| Person::new(Sex::Unknown)).collect();
        let (root, a, b, partner, hidden) =
            (&people[0], &people[1], &people[2], &people[3], &people[4]);
        let rs = vec![
            rel(RelationshipType::ParentChild, a, root),
            rel(RelationshipType::AdoptiveParent, b, root),
            rel(RelationshipType::StepParent, b, a),
            rel(RelationshipType::Spouse, a, b),
            rel(RelationshipType::Spouse, root, partner),
            rel(RelationshipType::ParentChild, hidden, b),
        ];
        let g = graph(&root.id, &rs, &people, Direction::Ancestors, 1);
        assert_eq!(
            g.levels.iter().map(Vec::len).collect::<Vec<_>>(),
            vec![1, 2]
        );
        let actual: HashSet<_> = g.edges.iter().map(|r| r.id.clone()).collect();
        let expected: HashSet<_> = rs[..3].iter().map(|r| r.id.clone()).collect();
        assert_eq!(actual, expected);
        let g = graph(&b.id, &rs, &people, Direction::Descendants, 1);
        let actual: HashSet<_> = g.edges.iter().map(|r| r.id.clone()).collect();
        assert_eq!(actual, expected);
    }

    #[test]
    fn multiple_partners_and_parental_types_preserve_exact_family_edges() {
        let people: Vec<_> = (0..8).map(|_| Person::new(Sex::Unknown)).collect();
        let (root, first, second, child, adopted, step, foster, outsider) = (
            &people[0], &people[1], &people[2], &people[3], &people[4], &people[5], &people[6],
            &people[7],
        );
        let rs = vec![
            rel(RelationshipType::Spouse, root, first),
            rel(RelationshipType::Spouse, second, root),
            rel(RelationshipType::ParentChild, root, child),
            rel(RelationshipType::ParentChild, first, child),
            rel(RelationshipType::AdoptiveParent, root, adopted),
            rel(RelationshipType::StepParent, second, adopted),
            rel(RelationshipType::ParentChild, second, step),
            rel(RelationshipType::Foster, root, foster),
        ];
        let g = graph(&root.id, &rs, &people, Direction::Family, 4);
        let visible: HashSet<_> = g.levels.iter().flatten().cloned().collect();
        assert_eq!(visible.len(), 7);
        assert!(!visible.contains(&outsider.id));
        let actual: HashSet<_> = g.edges.iter().map(|r| r.id.clone()).collect();
        let expected: HashSet<_> = rs.iter().map(|r| r.id.clone()).collect();
        assert_eq!(actual, expected);
        assert_eq!(g.edges.len(), rs.len());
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
        let all = graph_with_budget(
            &root.id,
            &rs,
            &people,
            Direction::Descendants,
            8,
            people.len(),
        );
        assert!(!all.truncated);
        assert_eq!(all.levels.iter().map(Vec::len).sum::<usize>(), 350);
        assert_eq!(all.edges.len(), 349);
    }
}
