//! Interactive globe with modern reference coastlines and recorded locations.
//! No historical borders, geocoding or travel routes are invented.
use super::*;
use crate::spatial_mesh;
use std::sync::{
    atomic::{AtomicU8, Ordering},
    Arc,
};
type V = [f32; 3];
type Lines = Vec<Vec<(f64, f64)>>;
const CAMERA: f32 = 4.0;
const HORIZON: f32 = 1.0 / CAMERA;
fn point(lat: f64, lon: f64, center_lat: f32, center_lon: f32) -> V {
    let a = (lat as f32).to_radians();
    let b = (lon as f32 - center_lon).to_radians();
    let t = center_lat.to_radians();
    let (sa, ca) = a.sin_cos();
    let (sb, cb) = b.sin_cos();
    let (st, ct) = t.sin_cos();
    [ca * sb, sa * ct - ca * cb * st, sa * st + ca * cb * ct]
}
fn project(p: V, center: egui::Pos2, scale: f32) -> egui::Pos2 {
    center + egui::vec2(p[0], -p[1]) * scale * (CAMERA / (CAMERA - p[2]))
}
fn visible(p: V) -> bool {
    p[2] >= HORIZON
}
fn normalized(p: V) -> V {
    let d = p.iter().map(|v| v * v).sum::<f32>().sqrt();
    p.map(|v| v / d.max(1e-6))
}
fn clipped(a: V, b: V) -> Option<(V, V)> {
    match (visible(a), visible(b)) {
        (true, true) => Some((a, b)),
        (false, false) => None,
        (av, _) => {
            let (mut front, mut back) = if av { (a, b) } else { (b, a) };
            for _ in 0..14 {
                let m = normalized(std::array::from_fn(|i| (front[i] + back[i]) * 0.5));
                if visible(m) {
                    front = m;
                } else {
                    back = m;
                }
            }
            Some(if av { (a, front) } else { (front, b) })
        }
    }
}
pub(super) struct Globe {
    lat: f32,
    lon: f32,
    zoom: f32,
    mesh_status: Arc<AtomicU8>,
}
impl Default for Globe {
    fn default() -> Self {
        Self {
            lat: 35.,
            lon: -35.,
            zoom: 1.,
            mesh_status: Arc::new(AtomicU8::new(0)),
        }
    }
}
pub(super) struct Scene<'a> {
    pub locations: &'a [(&'a Place, f64, f64)],
    pub counts: &'a std::collections::HashMap<PlaceId, usize>,
    pub labels: bool,
    pub coast: &'a Lines,
    pub borders: Option<&'a Lines>,
}
impl Globe {
    pub(super) fn focus(&mut self, lat: f64, lon: f64) {
        self.lat = lat as f32;
        self.lon = lon as f32;
        self.zoom = 1.;
    }
    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        scene: Scene<'_>,
        selected: &mut Option<PlaceId>,
    ) {
        ui.label(match self.mesh_status.load(Ordering::Acquire) {
            1 => "Native illuminated globe",
            2 => "Projected globe fallback",
            _ => "Geographic reference globe",
        });
        let Scene {
            locations,
            counts,
            labels,
            coast,
            borders,
        } = scene;
        ui.horizontal_wrapped(|ui| {
            if ui.button("Reset globe").clicked() {
                self.lat = 35.;
                self.lon = -35.;
                self.zoom = 1.;
            }
            if ui.button("Center selected").clicked() {
                if let Some((_, lat, lon)) = locations
                    .iter()
                    .find(|(p, _, _)| selected.as_ref() == Some(&p.id))
                {
                    self.focus(*lat, *lon);
                }
            }
            ui.add(egui::Slider::new(&mut self.zoom, 0.8..=2.5).text("Magnification"));
            ui.label("Rotate by dragging | select a location");
        });
        let height = (ui.available_height() * 0.70).clamp(250., 620.);
        let (area, response) = ui.allocate_exact_size(
            egui::vec2(ui.available_width().max(120.), height),
            egui::Sense::click_and_drag(),
        );
        if response.dragged() {
            let delta = ui.input(|i| i.pointer.delta());
            self.lon = (self.lon - delta.x * 0.35 + 180.).rem_euclid(360.) - 180.;
            self.lat = (self.lat + delta.y * 0.35).clamp(-90., 90.);
        }
        if response.hovered() {
            let d = ui.input(|i| i.smooth_scroll_delta.y);
            self.zoom = (self.zoom * (d * 0.0015).exp()).clamp(0.8, 2.5);
        }
        let painter = ui.painter_at(area);
        painter.rect_filled(area, 8., egui::Color32::from_rgb(13, 24, 36));
        let center = area.center();
        let scale =
            area.width().min(area.height()) * 0.44 * self.zoom * (1. - HORIZON * HORIZON).sqrt();
        let radius = scale / (1. - HORIZON * HORIZON).sqrt();
        let native = spatial_mesh::native_available(ui.ctx())
            && self.mesh_status.load(Ordering::Acquire) != 2;
        if native {
            let mut mesh = spatial_mesh::Mesh::default();
            mesh.sphere([0.; 3], 1., [0.10, 0.30, 0.44], 96);
            painter.add(spatial_mesh::callback(
                mesh,
                spatial_mesh::Camera {
                    scale,
                    distance: CAMERA,
                    pan: egui::Vec2::ZERO,
                    size: area.size(),
                },
                area,
                self.mesh_status.clone(),
                ui.ctx().clone(),
            ));
        } else {
            painter.circle_filled(center, radius, egui::Color32::from_rgb(24, 68, 91));
            painter.circle_stroke(
                center,
                radius,
                egui::Stroke::new(1.5_f32, egui::Color32::from_rgb(96, 142, 165)),
            );
        }
        let geo = |lat, lon| point(lat, lon, self.lat, self.lon);
        let draw = |path: &[(f64, f64)], color: egui::Color32, width: f32| {
            for pair in path.windows(2) {
                let a = geo(pair[0].0, pair[0].1);
                let b = geo(pair[1].0, pair[1].1);
                if let Some((a, b)) = clipped(a, b) {
                    painter.line_segment(
                        [project(a, center, scale), project(b, center, scale)],
                        egui::Stroke::new(width, color),
                    );
                }
            }
        };
        let grid = egui::Color32::from_rgba_unmultiplied(154, 193, 211, 75);
        for lat in (-60..=60).step_by(30) {
            let path: Vec<_> = (-180..=180)
                .step_by(5)
                .map(|lon| (lat as f64, lon as f64))
                .collect();
            draw(&path, grid, 0.7);
        }
        for lon in (-180..180).step_by(30) {
            let path: Vec<_> = (-90..=90)
                .step_by(5)
                .map(|lat| (lat as f64, lon as f64))
                .collect();
            draw(&path, grid, 0.7);
        }
        for path in coast {
            draw(path, egui::Color32::from_rgb(167, 208, 197), 1.15);
        }
        if let Some(borders) = borders {
            for path in borders {
                draw(path, egui::Color32::from_rgb(114, 143, 157), 0.65);
            }
        }
        let mut markers: Vec<_> = locations
            .iter()
            .filter_map(|(place, lat, lon)| {
                let p = geo(*lat, *lon);
                visible(p).then_some((*place, p, project(p, center, scale)))
            })
            .filter(|(_, _, p)| area.contains(*p))
            .collect();
        markers.sort_by(|a, b| a.1[2].total_cmp(&b.1[2]));
        let pointer = response.hover_pos();
        let hit = pointer.and_then(|p| {
            markers
                .iter()
                .rev()
                .filter(|(_, _, at)| p.distance(*at) <= 10.)
                .min_by(|a, b| p.distance(a.2).total_cmp(&p.distance(b.2)))
                .map(|(place, _, _)| *place)
        });
        if response.clicked() {
            if let Some(p) = hit {
                *selected = Some(p.id.clone());
            }
        }
        for (place, _, at) in &markers {
            let active = selected.as_ref() == Some(&place.id);
            let color = if active {
                egui::Color32::GOLD
            } else {
                egui::Color32::from_rgb(112, 224, 206)
            };
            painter.circle_filled(
                *at,
                if active { 8. } else { 5. },
                egui::Color32::from_rgb(14, 30, 41),
            );
            painter.circle_filled(*at, if active { 5. } else { 3.5 }, color);
        }
        if labels {
            let mut used: Vec<egui::Rect> = Vec::new();
            markers.sort_by_key(|(p, _, _)| selected.as_ref() != Some(&p.id));
            for (place, _, at) in &markers {
                let galley = painter.layout(
                    place.name.clone(),
                    egui::FontId::proportional(12.),
                    egui::Color32::WHITE,
                    160.,
                );
                for delta in [
                    egui::vec2(9., -galley.size().y / 2.),
                    egui::vec2(-galley.size().x - 9., -galley.size().y / 2.),
                    egui::vec2(0., 9.),
                ] {
                    let pos = *at + delta;
                    let rect = egui::Rect::from_min_size(pos, galley.size()).expand(3.);
                    if area.contains_rect(rect)
                        && !used.iter().any(|r| r.intersects(rect))
                        && !markers.iter().any(|(_, _, p)| rect.expand(4.).contains(*p))
                    {
                        painter.rect_filled(rect, 3., egui::Color32::from_rgb(21, 43, 55));
                        painter.galley(pos, galley.clone(), egui::Color32::WHITE);
                        used.push(rect);
                        break;
                    }
                }
            }
        }
        if let Some(p) = hit {
            response.on_hover_text(format!(
                "{} | {} recorded event(s)",
                p.name,
                counts.get(&p.id).copied().unwrap_or(0)
            ));
        }
        painter.text(
            area.left_bottom() + egui::vec2(12., -10.),
            egui::Align2::LEFT_BOTTOM,
            format!(
                "{} of {} coordinate locations visible | modern reference",
                markers.len(),
                locations.len()
            ),
            egui::FontId::proportional(11.),
            egui::Color32::from_rgb(185, 207, 222),
        );
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn globe_orientation_and_horizon() {
        let p = point(48.6, 7.8, 48.6, 7.8);
        assert!((p[2] - 1.).abs() < 1e-5);
        assert!(!visible(point(-48.6, 187.8, 48.6, 7.8)));
        let a = point(0., 0., 0., 0.);
        let b = point(0., 100., 0., 0.);
        let (_, edge) = clipped(a, b).unwrap();
        assert!((edge[2] - HORIZON).abs() < 0.001);
        assert!(clipped([0., 0., -1.], [1., 0., 0.]).is_none());
    }
}
