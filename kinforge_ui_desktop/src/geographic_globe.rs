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
pub(super) type Connection = ((f64, f64), (f64, f64));
const CAMERA: f32 = 4.0;
const HORIZON: f32 = 1.0 / CAMERA;
const MAX_GLOBE_ZOOM: f32 = 65536.;
fn point(lat: f64, lon: f64, center_lat: f64, center_lon: f64) -> V {
    let a = lat.to_radians();
    let b = (lon - center_lon).to_radians();
    let t = center_lat.to_radians();
    let (sa, ca) = a.sin_cos();
    let (sb, cb) = b.sin_cos();
    let (st, ct) = t.sin_cos();
    [
        (ca * sb) as f32,
        (sa * ct - ca * cb * st) as f32,
        (sa * st + ca * cb * ct) as f32,
    ]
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
/// Dashed great-circle reference, not a reconstruction of historical travel.
/// Antipodal locations have no unique shortest arc and are omitted.
fn arc(a: V, b: V) -> Vec<V> {
    let dot = a
        .iter()
        .zip(b)
        .map(|(x, y)| x * y)
        .sum::<f32>()
        .clamp(-1., 1.);
    if !(-0.9999..0.9999999).contains(&dot) {
        return Vec::new();
    }
    let theta = dot.acos();
    let n = ((theta.to_degrees() / 2.).ceil() as usize).clamp(2, 96);
    (0..=n)
        .map(|i| {
            let t = i as f32 / n as f32;
            normalized(std::array::from_fn(|j| {
                (a[j] * ((1. - t) * theta).sin() + b[j] * (t * theta).sin()) / theta.sin()
            }))
        })
        .collect()
}
/// Stable screen-space grouping. Membership is an explicit list, never a
/// fabricated centroid coordinate or automatic choice of an identity.
fn clusters(points: &[egui::Pos2], threshold: f32) -> Vec<Vec<usize>> {
    let mut result: Vec<Vec<usize>> = Vec::new();
    for (i, p) in points.iter().enumerate() {
        if let Some(group) = result
            .iter_mut()
            .find(|g| g.iter().all(|j| points[*j].distance(*p) <= threshold))
        {
            group.push(i);
        } else {
            result.push(vec![i]);
        }
    }
    result
}
fn cluster_label(
    at: egui::Pos2,
    size: egui::Vec2,
    area: egui::Rect,
    used: &[egui::Rect],
    centers: &[egui::Pos2],
) -> Option<egui::Rect> {
    let candidates = [
        egui::vec2(22., -size.y / 2.),
        egui::vec2(-size.x - 22., -size.y / 2.),
        egui::vec2(-size.x / 2., 22.),
        egui::vec2(-size.x / 2., -size.y - 22.),
    ];
    candidates
        .into_iter()
        .map(|delta| egui::Rect::from_min_size(at + delta, size).expand(3.))
        .find(|rect| {
            area.contains_rect(*rect)
                && !used.iter().any(|r| r.intersects(*rect))
                && !centers.iter().any(|p| rect.expand(14.).contains(*p))
        })
}
pub(super) struct Globe {
    cluster_members: Vec<PlaceId>,
    lat: f64,
    lon: f64,
    zoom: f32,
    mesh_status: Arc<AtomicU8>,
}
impl Default for Globe {
    fn default() -> Self {
        Self {
            cluster_members: Vec::new(),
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
    pub historical: &'a Lines,
    pub rasters: &'a crate::historical_raster::Rasters,
    pub modern_rasters: Option<&'a crate::historical_raster::Rasters>,
    pub historical_year: i32,
    pub connections: &'a [Connection],
}
impl Globe {
    pub(super) fn focus(&mut self, lat: f64, lon: f64) {
        self.lat = lat;
        self.lon = lon;
        self.zoom = 1.;
    }
    pub(super) fn magnify(&mut self, zoom: f32) {
        self.zoom = zoom.clamp(0.8, MAX_GLOBE_ZOOM);
    }

    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        scene: Scene<'_>,
        selected: &mut Option<PlaceId>,
    ) {
        ui.label(match self.mesh_status.load(Ordering::Acquire) {
            1 => "Native illuminated 3D world globe",
            2 => "3D renderer unavailable; projected reference fallback",
            _ => "Geographic reference globe",
        });
        let Scene {
            locations,
            counts,
            labels,
            coast,
            borders,
            historical,
            rasters,
            modern_rasters,
            historical_year,
            connections,
        } = scene;
        ui.horizontal_wrapped(|ui| {
            if ui.button("Reset globe").clicked() {
                self.cluster_members.clear();
                self.lat = 35.;
                self.lon = -35.;
                self.zoom = 1.;
            }
            if ui.button("Center selected").clicked() {
                if let Some((_, lat, lon)) = locations
                    .iter()
                    .find(|(p, _, _)| selected.as_ref() == Some(&p.id))
                {
                    let zoom = self.zoom;
                    self.focus(*lat, *lon);
                    self.magnify(zoom);
                }
            }
            ui.add(
                egui::Slider::new(&mut self.zoom, 0.8..=MAX_GLOBE_ZOOM)
                    .logarithmic(true)
                    .text("Magnification"),
            );
            if ui.button("Local detail").clicked() {
                if let Some((_, lat, lon)) = locations
                    .iter()
                    .find(|(p, _, _)| selected.as_ref() == Some(&p.id))
                {
                    self.focus(*lat, *lon);
                    self.magnify(32768.);
                }
            }
            ui.label("Drag to rotate").on_hover_text(
                "Drag to rotate, scroll to magnify, select a marker for location evidence.",
            );
        });
        let height = viewport_height(ui.available_height());
        let (area, response) = ui.allocate_exact_size(
            egui::vec2(ui.available_width().max(120.), height),
            egui::Sense::click_and_drag(),
        );
        if response.dragged() {
            let delta = ui.input(|i| i.pointer.delta());
            let degrees_per_point = 150. / area.size().min_elem().max(1.) / self.zoom.max(0.8);
            self.lon =
                (self.lon - (delta.x * degrees_per_point) as f64 + 180.).rem_euclid(360.) - 180.;
            self.lat = (self.lat + (delta.y * degrees_per_point) as f64).clamp(-90., 90.);
        }
        if response.hovered() {
            let d = ui.input(|i| i.smooth_scroll_delta.y);
            self.zoom = (self.zoom * (d * 0.0015).exp()).clamp(0.8, MAX_GLOBE_ZOOM);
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
            painter.add(spatial_mesh::globe_callback(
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
                [self.lat as f32, self.lon as f32],
            ));
        } else {
            if radius >= area.size().length() * 0.5 {
                painter.rect_filled(area, 0., egui::Color32::from_rgb(24, 68, 91));
            } else {
                painter.circle_filled(center, radius, egui::Color32::from_rgb(24, 68, 91));
                painter.circle_stroke(
                    center,
                    radius,
                    egui::Stroke::new(1.5_f32, egui::Color32::from_rgb(96, 142, 165)),
                );
            }
        }
        let geo = |lat, lon| point(lat, lon, self.lat, self.lon);
        if let Some(modern) = modern_rasters {
            if self.zoom >= 8. {
                modern.draw_globe(&painter, 0, &|lat, lon| {
                    let p = geo(lat, lon);
                    visible(p).then(|| project(p, center, scale))
                });
            }
        }
        rasters.draw_globe(&painter, historical_year, &|lat, lon| {
            let p = geo(lat, lon);
            visible(p).then(|| project(p, center, scale))
        });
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
        if self.zoom <= 32. {
            for path in coast {
                draw(
                    path,
                    egui::Color32::from_rgba_unmultiplied(180, 220, 215, 85),
                    0.65,
                );
            }
        }
        if let Some(borders) = borders {
            for path in borders {
                draw(path, egui::Color32::from_rgb(114, 143, 157), 0.65);
            }
        }
        for path in historical {
            draw(path, egui::Color32::from_rgb(242, 192, 103), 1.6);
        }
        for (a, b) in connections {
            for (i, pair) in arc(geo(a.0, a.1), geo(b.0, b.1)).windows(2).enumerate() {
                if i % 2 == 0 {
                    if let Some((a, b)) = clipped(pair[0], pair[1]) {
                        painter.line_segment(
                            [project(a, center, scale), project(b, center, scale)],
                            egui::Stroke::new(2_f32, egui::Color32::from_rgb(242, 192, 103)),
                        );
                    }
                }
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
        markers.sort_by_key(|a| a.0.id.as_str());
        let positions: Vec<_> = markers.iter().map(|m| m.2).collect();
        let groups = clusters(&positions, 18.);
        let centers: Vec<_> = groups
            .iter()
            .map(|g| {
                let sum = g
                    .iter()
                    .fold(egui::Vec2::ZERO, |s, i| s + positions[*i].to_vec2());
                (sum / g.len() as f32).to_pos2()
            })
            .collect();
        let hit = response.hover_pos().and_then(|p| {
            centers
                .iter()
                .enumerate()
                .filter(|(i, c)| p.distance(**c) <= if groups[*i].len() > 1 { 14. } else { 9. })
                .min_by(|a, b| p.distance(*a.1).total_cmp(&p.distance(*b.1)))
                .map(|(i, _)| i)
        });
        if response.clicked() {
            self.cluster_members.clear();
            if let Some(i) = hit {
                if groups[i].len() == 1 {
                    *selected = Some(markers[groups[i][0]].0.id.clone());
                } else {
                    self.cluster_members =
                        groups[i].iter().map(|j| markers[*j].0.id.clone()).collect();
                }
            }
        }
        for (i, group) in groups.iter().enumerate() {
            let at = centers[i];
            let active = group
                .iter()
                .any(|j| selected.as_ref() == Some(&markers[*j].0.id));
            let color = if active {
                egui::Color32::GOLD
            } else {
                egui::Color32::from_rgb(112, 224, 206)
            };
            if group.len() > 1 {
                painter.circle_filled(at, 13., egui::Color32::from_rgb(16, 48, 60));
                painter.circle_stroke(at, 13., egui::Stroke::new(2_f32, color));
                painter.text(
                    at,
                    egui::Align2::CENTER_CENTER,
                    group.len().to_string(),
                    egui::FontId::proportional(12.),
                    color,
                );
            } else {
                painter.circle_filled(
                    at,
                    if active { 8. } else { 5. },
                    egui::Color32::from_rgb(14, 30, 41),
                );
                painter.circle_filled(at, if active { 5. } else { 3.5 }, color);
            }
        }
        if labels {
            let mut used: Vec<egui::Rect> = Vec::new();
            for (i, group) in groups.iter().enumerate() {
                let at = centers[i];
                let title = if group.len() == 1 {
                    markers[group[0]].0.name.clone()
                } else {
                    format!("{} nearby locations", group.len())
                };
                let galley = painter.layout(
                    title,
                    egui::FontId::proportional(13.),
                    egui::Color32::WHITE,
                    180.,
                );
                if let Some(rect) = cluster_label(at, galley.size(), area, &used, &centers) {
                    painter.rect_filled(rect, 3., egui::Color32::from_rgb(21, 43, 55));
                    painter.galley(rect.min + egui::vec2(3., 3.), galley, egui::Color32::WHITE);
                    used.push(rect);
                }
            }
        }
        if let Some(i) = hit {
            response.on_hover_text(
                groups[i]
                    .iter()
                    .map(|j| {
                        let p = markers[*j].0;
                        format!(
                            "{} | {} recorded event(s)",
                            p.name,
                            counts.get(&p.id).copied().unwrap_or(0)
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n"),
            );
        }
        self.cluster_members
            .retain(|id| locations.iter().any(|(p, _, _)| &p.id == id));
        if !self.cluster_members.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.strong("Choose a nearby location:");
                if ui.small_button("Close").clicked() {
                    self.cluster_members.clear();
                }
                for (p, lat, lon) in locations {
                    if self.cluster_members.contains(&p.id) && ui.button(&p.name).clicked() {
                        *selected = Some(p.id.clone());
                        let zoom = self.zoom;
                        self.focus(*lat, *lon);
                        self.magnify(zoom);
                        self.cluster_members.clear();
                        break;
                    }
                }
            });
        }
        let source = if self.zoom >= 8.
            && modern_rasters.is_some_and(|r| r.coverage_at(self.lat, self.lon))
        {
            "Regional aerial reference (modern)"
        } else if self.zoom > 20. {
            "NASA 2004 global reference; enlarged, not street imagery"
        } else {
            "NASA GSFC Blue Marble, April 2004"
        };
        painter.text(
            area.left_bottom() + egui::vec2(12., -10.),
            egui::Align2::LEFT_BOTTOM,
            format!(
                "{} of {} coordinate locations visible | {source}",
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
    fn cluster_labels_remain_visible_with_own_marker_clearance() {
        let area = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400., 250.));
        let centers = [egui::pos2(150., 100.), egui::pos2(180., 100.)];
        let a = cluster_label(centers[0], egui::vec2(100., 24.), area, &[], &centers).unwrap();
        let b = cluster_label(centers[1], egui::vec2(100., 24.), area, &[a], &centers).unwrap();
        assert!(!a.intersects(b));
        assert!(centers
            .iter()
            .all(|p| !a.expand(14.).contains(*p) && !b.expand(14.).contains(*p)));
    }
    #[test]
    fn clusters_keep_all_identities_and_arc_respects_ambiguity() {
        let p = [
            egui::pos2(10., 10.),
            egui::pos2(14., 12.),
            egui::pos2(80., 80.),
        ];
        assert_eq!(clusters(&p, 18.), vec![vec![0, 1], vec![2]]);
        let a = [0., 0., 1.];
        let b = [1., 0., 0.];
        let path = arc(a, b);
        assert!(path.len() > 20);
        assert_eq!(path[0], a);
        assert!(path
            .iter()
            .all(|p| (p.iter().map(|x| x * x).sum::<f32>() - 1.).abs() < 1e-5));
        assert!(arc(a, [0., 0., -1.]).is_empty());
    }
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

/// Reserve room for the location list; never force a canvas past the visible
/// workspace at small window sizes.
pub(super) fn viewport_height(available: f32) -> f32 {
    (available - 64.).clamp(1., 1400.)
}

#[cfg(test)]
#[test]
fn globe_canvas_reserves_location_list_space() {
    assert_eq!(viewport_height(350.), 286.);
    assert_eq!(viewport_height(900.), 836.);
    assert_eq!(viewport_height(60.), 1.);
    for h in [120., 180., 250., 400., 800.] {
        assert!(viewport_height(h) <= h - 64.);
    }
}
