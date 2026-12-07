use super::*;
use std::f32::consts::TAU;

pub(super) struct Spatial {
    yaw: f32,
    pitch: f32,
    pan: egui::Vec2,
    zoom: f32,
}

impl Default for Spatial {
    fn default() -> Self {
        Self {
            yaw: 0.35,
            pitch: -0.23,
            pan: egui::Vec2::ZERO,
            zoom: 1.0,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Point {
    x: f32,
    y: f32,
    z: f32,
}

fn layout(g: &Graph, direction: Direction) -> HashMap<PersonId, Point> {
    let mut points = HashMap::new();
    let levels = g.levels.len().max(1) as f32;
    for (i, row) in g.levels.iter().enumerate() {
        let radius = if i == 0 {
            0.0
        } else {
            (row.len() as f32).sqrt() * 0.60 + 0.40
        };
        let y = if direction == Direction::Ancestors {
            1.0
        } else {
            -1.0
        } * (i as f32)
            * 1.25;
        for (j, id) in row.iter().enumerate() {
            let angle = TAU * j as f32 / row.len().max(1) as f32 + i as f32 * 0.72;
            points.insert(
                id.clone(),
                Point {
                    x: radius * angle.cos(),
                    y: y + (levels - 1.0)
                        * if direction == Direction::Ancestors {
                            -0.625
                        } else {
                            0.625
                        },
                    z: radius * angle.sin(),
                },
            );
        }
    }
    points
}

fn rotate(p: Point, yaw: f32, pitch: f32) -> Point {
    let (sy, cy) = yaw.sin_cos();
    let (sp, cp) = pitch.sin_cos();
    let x = p.x * cy + p.z * sy;
    let z = -p.x * sy + p.z * cy;
    Point {
        x,
        y: p.y * cp - z * sp,
        z: p.y * sp + z * cp,
    }
}

fn project(
    p: Point,
    area: egui::Rect,
    scale: f32,
    camera: f32,
    pan: egui::Vec2,
) -> (egui::Pos2, f32) {
    let perspective = (camera / (camera - p.z).max(camera * 0.25)).clamp(0.25, 4.0);
    (
        area.center() + pan + egui::vec2(p.x, -p.y) * scale * perspective,
        perspective,
    )
}

impl Spatial {
    pub(super) fn reset(&mut self) {
        *self = Self::default();
    }
    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        g: &Graph,
        names: &HashMap<PersonId, String>,
        focal: &PersonId,
        direction: Direction,
        highlight: &HashSet<RelationshipId>,
    ) -> Option<PersonId> {
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::Slider::new(&mut self.yaw, -std::f32::consts::PI..=std::f32::consts::PI)
                    .text("Orbit"),
            );
            ui.add(egui::Slider::new(&mut self.pitch, -1.45..=1.45).text("Tilt"));
            ui.add(egui::Slider::new(&mut self.zoom, 0.35..=3.5).text("3D zoom"));
            if ui.button("Reset camera").clicked() {
                self.reset();
            }
        });
        ui.label("Drag to orbit; Shift-drag to pan. Select a person sphere or label to explore.");
        let (area, response) = ui.allocate_exact_size(
            egui::vec2(
                ui.available_width().max(180.0),
                ui.available_height().max(260.0),
            ),
            egui::Sense::click_and_drag(),
        );
        if response.dragged() {
            let (delta, shift) = ui.input(|i| (i.pointer.delta(), i.modifiers.shift));
            if shift {
                self.pan =
                    (self.pan + delta).clamp(egui::Vec2::splat(-4000.0), egui::Vec2::splat(4000.0));
            } else {
                self.yaw = (self.yaw + delta.x * 0.009 + std::f32::consts::PI).rem_euclid(TAU)
                    - std::f32::consts::PI;
                self.pitch = (self.pitch + delta.y * 0.009).clamp(-1.45, 1.45);
            }
        }
        let points = layout(g, direction);
        let extent = points
            .values()
            .map(|p| (p.x * p.x + p.y * p.y + p.z * p.z).sqrt())
            .fold(1.0_f32, f32::max);
        let scale = area.width().min(area.height()) * 0.36 / extent * self.zoom;
        let camera = extent * 2.8;
        let mut projected = HashMap::new();
        let mut order = Vec::new();
        for (id, p) in points {
            let p = rotate(p, self.yaw, self.pitch);
            let (position, magnification) = project(p, area, scale, camera, self.pan);
            projected.insert(id.clone(), (position, magnification));
            order.push((id, p.z));
        }
        order.sort_by(|a, b| {
            a.1.total_cmp(&b.1)
                .then_with(|| a.0.as_str().cmp(&b.0.as_str()))
        });
        let painter = ui.painter_at(area);
        painter.rect_filled(area, 8.0, egui::Color32::from_rgb(18, 31, 43));
        for relationship in &g.edges {
            if let (Some((a, _)), Some((b, _))) = (
                projected.get(&relationship.person1_id),
                projected.get(&relationship.person2_id),
            ) {
                let color = if highlight.contains(&relationship.id) {
                    egui::Color32::GOLD
                } else {
                    relationship_color(&relationship.rel_type)
                };
                painter.line_segment(
                    [*a, *b],
                    egui::Stroke::new(
                        if highlight.contains(&relationship.id) {
                            3.5_f32
                        } else {
                            1.5_f32
                        },
                        color,
                    ),
                );
            }
        }
        let mut selected = None;
        let click = response
            .clicked()
            .then(|| response.interact_pointer_pos())
            .flatten();
        let hover = response.hover_pos();
        let mut hovered = None;
        for (id, _) in order {
            let (at, m) = projected[&id];
            let radius = (10.0 * m * self.zoom.sqrt()).clamp(5.0, 24.0);
            let label = names
                .get(&id)
                .map(String::as_str)
                .unwrap_or("Missing record");
            let is_focus = &id == focal;
            let color = if is_focus {
                egui::Color32::from_rgb(255, 193, 87)
            } else {
                egui::Color32::from_rgb(78, 174, 196)
            };
            painter.circle_filled(at, radius, egui::Color32::from_rgb(8, 17, 25));
            painter.circle_filled(
                at - egui::vec2(radius * 0.12, radius * 0.15),
                radius * 0.86,
                color,
            );
            painter.circle_filled(
                at - egui::vec2(radius * 0.32, radius * 0.34),
                radius * 0.25,
                egui::Color32::from_rgb(219, 240, 245),
            );
            let galley = painter.layout_no_wrap(
                label.to_string(),
                egui::FontId::proportional((12.0 * m).clamp(9.0, 17.0)),
                egui::Color32::WHITE,
            );
            let label_pos = at + egui::vec2(-galley.size().x / 2.0, radius + 3.0);
            let label_rect = egui::Rect::from_min_size(label_pos, galley.size()).expand(2.0);
            if is_focus || order_visible(g, m) {
                painter.rect_filled(
                    label_rect,
                    3.0,
                    egui::Color32::from_rgba_unmultiplied(12, 24, 34, 210),
                );
                painter.galley(label_pos, galley, egui::Color32::WHITE);
            }
            let hit = |p: egui::Pos2| {
                p.distance(at) <= radius + 4.0
                    || ((is_focus || order_visible(g, m)) && label_rect.contains(p))
            };
            if click.is_some_and(hit) {
                selected = Some(id.clone());
            }
            if hover.is_some_and(hit) {
                hovered = Some(id);
            }
        }
        if let Some(id) = hovered {
            let roles = g
                .edges
                .iter()
                .filter(|r| r.person1_id == id || r.person2_id == id)
                .map(|r| {
                    format!(
                        "{}: {}",
                        relation_label(r, &id),
                        names
                            .get(if r.person1_id == id {
                                &r.person2_id
                            } else {
                                &r.person1_id
                            })
                            .map(String::as_str)
                            .unwrap_or("Missing record")
                    )
                })
                .collect::<Vec<_>>()
                .join("\n");
            response.on_hover_text(format!(
                "{}\n{}",
                names
                    .get(&id)
                    .map(String::as_str)
                    .unwrap_or("Missing record"),
                roles
            ));
        }
        selected
    }
}

fn order_visible(g: &Graph, m: f32) -> bool {
    g.levels.iter().map(Vec::len).sum::<usize>() <= 70 || m > 1.15
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn orbit_rotates_real_depth_and_projection_is_finite() {
        let p = Point {
            x: 2.,
            y: 0.,
            z: 0.,
        };
        let r = rotate(p, std::f32::consts::FRAC_PI_2, 0.);
        assert!(r.x.abs() < 1e-5);
        assert!((r.z + 2.).abs() < 1e-5);
        let a = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800., 500.));
        let (_, near) = project(
            Point {
                x: 1.,
                y: 0.,
                z: 2.,
            },
            a,
            50.,
            10.,
            egui::Vec2::ZERO,
        );
        let (far_pos, far) = project(
            Point {
                x: 1.,
                y: 0.,
                z: -2.,
            },
            a,
            50.,
            10.,
            egui::Vec2::ZERO,
        );
        assert!(near > far);
        assert!(far_pos.x.is_finite() && far_pos.y.is_finite());
    }
}
