use super::*;
use crate::spatial_mesh;
use std::f32::consts::TAU;
use std::sync::{
    atomic::{AtomicU8, Ordering},
    Arc,
};

#[derive(Clone, Copy, Debug)]
struct CameraPose {
    yaw: f32,
    pitch: f32,
    pan: egui::Vec2,
    zoom: f32,
}
#[derive(Clone, Copy, Debug)]
struct CameraFlight {
    from: CameraPose,
    to: CameraPose,
    start: f64,
}
impl CameraFlight {
    fn sample(self, now: f64) -> (CameraPose, bool) {
        let t = ((now - self.start) / 0.36).clamp(0., 1.) as f32;
        if t >= 1. {
            return (self.to, true);
        }
        let ease = t * t * (3. - 2. * t);
        let angle = (self.to.yaw - self.from.yaw + std::f32::consts::PI).rem_euclid(TAU)
            - std::f32::consts::PI;
        (
            CameraPose {
                yaw: (self.from.yaw + angle * ease + std::f32::consts::PI).rem_euclid(TAU)
                    - std::f32::consts::PI,
                pitch: egui::lerp(self.from.pitch..=self.to.pitch, ease),
                pan: self.from.pan + (self.to.pan - self.from.pan) * ease,
                zoom: (egui::lerp(self.from.zoom.ln()..=self.to.zoom.ln(), ease)).exp(),
            },
            false,
        )
    }
}
struct NodePhoto {
    title: String,
    texture: egui::TextureHandle,
}
const MAX_PHOTO_CACHE: usize = 64;
fn initials(name: &str) -> String {
    name.split_whitespace()
        .filter_map(|word| word.chars().next())
        .take(2)
        .flat_map(char::to_uppercase)
        .collect()
}
fn photo_thumbnail(bytes: &[u8]) -> Result<egui::ColorImage, String> {
    let format = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        image::ImageFormat::Png
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        image::ImageFormat::Jpeg
    } else {
        return Err("Not a supported photograph".into());
    };
    let mut reader = image::ImageReader::with_format(std::io::Cursor::new(bytes), format);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    limits.max_alloc = Some(96 * 1024 * 1024);
    reader.limits(limits);
    let decoded = reader.decode().map_err(|e| e.to_string())?;
    // Preserve the full image, including group photographs: fit, not crop.
    let fit = decoded.thumbnail(128, 128).to_rgba8();
    let mut thumb = image::RgbaImage::from_pixel(128, 128, image::Rgba([26, 40, 51, 255]));
    let x = i64::from((128 - fit.width()) / 2);
    let y = i64::from((128 - fit.height()) / 2);
    image::imageops::overlay(&mut thumb, &fit, x, y);
    Ok(egui::ColorImage::from_rgba_unmultiplied(
        [128, 128],
        thumb.as_raw(),
    ))
}
fn linked_photo(
    app: &kinforge_app::Application,
    id: &PersonId,
    ctx: &egui::Context,
) -> Option<NodePhoto> {
    let mut media = app.list_media_for_person(id).ok()?;
    media.retain(|m| m.media_type == MediaType::Photo);
    media.sort_by(|a, b| {
        a.title
            .cmp(&b.title)
            .then_with(|| a.id.as_str().cmp(&b.id.as_str()))
    });
    for photo in media.into_iter().take(8) {
        let Ok(original) = app.database().get_original(&photo.id) else {
            continue;
        };
        let Ok(thumb) = photo_thumbnail(&original.bytes) else {
            continue;
        };
        return Some(NodePhoto {
            title: photo.title,
            texture: ctx.load_texture(
                format!("tree-photo-{}", photo.id),
                thumb,
                egui::TextureOptions::LINEAR,
            ),
        });
    }
    None
}
pub(super) struct Spatial {
    photos: HashMap<PersonId, Option<NodePhoto>>,
    flight: Option<CameraFlight>,
    yaw: f32,
    pitch: f32,
    pan: egui::Vec2,
    zoom: f32,
    solid_mesh: bool,
    camera_open: bool,
    layered_family: bool,
    mesh_status: Arc<AtomicU8>,
}

impl Default for Spatial {
    fn default() -> Self {
        Self {
            flight: None,
            photos: HashMap::new(),
            yaw: 0.35,
            pitch: -0.23,
            pan: egui::Vec2::ZERO,
            zoom: 1.0,
            solid_mesh: true,
            camera_open: false,
            layered_family: true,
            mesh_status: Arc::new(AtomicU8::new(0)),
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Point {
    x: f32,
    y: f32,
    z: f32,
}

/// Two staggered rows are purely spatial packing, not additional generations.
fn child_position(i: usize, count: usize, layered: bool) -> Point {
    if !layered || count <= 5 {
        return Point {
            x: (i as f32 - (count.saturating_sub(1) as f32) * 0.5) * 1.3,
            y: -1.65,
            z: 0.,
        };
    }
    let cols = count.div_ceil(2);
    let row = i / cols;
    let n = if row == 0 { cols } else { count - cols };
    Point {
        x: ((i % cols) as f32 - (n.saturating_sub(1) as f32) * 0.5) * 1.65,
        y: -1.65 - row as f32 * 1.60,
        z: if row == 0 { -0.35 } else { 0.70 },
    }
}
fn layout(g: &Graph, direction: Direction, layered: bool) -> HashMap<PersonId, Point> {
    let mut points = HashMap::new();
    if direction == Direction::Family {
        for (label, row) in chart_rows(g, direction) {
            let (y, z) = match label.as_str() {
                "Parents" => (1.65, 0.0),
                "Individual and recorded spouses" => (0.0, 0.0),
                "Children" => (-1.65, 0.0),
                "Siblings / shared recorded parents" => (0.0, -2.4),
                "Other parents of children / partner's children" => (-1.65, -2.4),
                _ => (0.0, 2.4),
            };
            let count = row.len();
            let middle = (count.saturating_sub(1)) as f32 * 0.5;
            for (i, id) in row.into_iter().enumerate() {
                points.insert(
                    id,
                    if label == "Children" {
                        child_position(i, count, layered)
                    } else {
                        Point {
                            x: (i as f32 - middle) * 1.3,
                            y,
                            z,
                        }
                    },
                );
            }
        }
        return points;
    }
    if direction == Direction::Extended {
        let (generation, _) = relative_generations(g);
        let mut bands = std::collections::BTreeMap::<i32, Vec<&PersonId>>::new();
        let mut unknown = Vec::new();
        for id in g.levels.iter().flatten() {
            if let Some(level) = generation.get(id) {
                bands.entry(*level).or_default().push(id);
            } else {
                unknown.push(id);
            }
        }
        for (level, row) in bands {
            // Pack wide bands onto multiple depth rows, without implying
            // additional generations or placing people on identical points.
            let columns = (row.len() as f32).sqrt().ceil().max(1.) as usize;
            for (i, id) in row.iter().enumerate() {
                let first = i / columns * columns;
                let count = (row.len() - first).min(columns);
                points.insert(
                    (*id).clone(),
                    Point {
                        x: ((i % columns) as f32 - (count - 1) as f32 * 0.5) * 1.7,
                        y: -(level as f32) * 2.0,
                        z: (i / columns) as f32 * 1.7,
                    },
                );
            }
        }
        let max_depth = points.values().map(|p| p.z).fold(0., f32::max) + 2.4;
        for (i, id) in unknown.iter().enumerate() {
            points.insert(
                (*id).clone(),
                Point {
                    x: (i as f32 - (unknown.len() - 1) as f32 * 0.5) * 1.7,
                    y: 0.,
                    z: max_depth,
                },
            );
        }
        return points;
    }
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

/// Intersect the exact solid card used by the GPU renderer, in camera depth.
fn card_hit(
    pointer: egui::Pos2,
    area: egui::Rect,
    scale: f32,
    camera: f32,
    pan: egui::Vec2,
    card: spatial_mesh::IdentityCard,
) -> Option<f32> {
    if !area.contains(pointer) || scale <= 0. || camera <= 0. {
        return None;
    }
    let delta = pointer - area.center() - pan;
    let direction = [delta.x / (scale * camera), -delta.y / (scale * camera), -1.];
    card.intersect([0., 0., camera], direction, camera * 0.15, camera * 2.5)
}

/// Keep labels in a foreground depth layer so relationship tubes cannot
/// obscure their text. If no safe layer exists, retain readable 2D labels.
fn foreground_label_z(camera: f32, scale: f32, nearest_front: f32) -> Option<f32> {
    if !camera.is_finite()
        || camera <= 0.
        || !scale.is_finite()
        || scale <= 0.
        || !nearest_front.is_finite()
    {
        return None;
    }
    let front = (nearest_front + 3. / scale + camera * 0.03).max(camera * 0.55);
    (front <= camera * 0.74).then_some(front)
}

fn project_card_point(
    p: [f32; 3],
    area: egui::Rect,
    scale: f32,
    camera: f32,
    pan: egui::Vec2,
) -> egui::Pos2 {
    project(
        Point {
            x: p[0],
            y: p[1],
            z: p[2],
        },
        area,
        scale,
        camera,
        pan,
    )
    .0
}

impl Spatial {
    #[cfg(feature = "native-qa")]
    #[allow(dead_code)]
    pub(super) fn qa_camera(&mut self, open: bool) {
        self.camera_open = open;
    }
    pub(super) fn invalidate_portraits(&mut self) {
        self.photos.clear();
    }
    pub(super) fn load_visible_photo(
        &mut self,
        g: &Graph,
        focal: &PersonId,
        app: &kinforge_app::Application,
        ctx: &egui::Context,
    ) {
        let wanted: Vec<_> = std::iter::once(focal)
            .chain(g.levels.iter().flatten().filter(|id| *id != focal))
            .take(MAX_PHOTO_CACHE)
            .collect();
        self.load_photos_for_ids(&wanted, app, ctx);
    }
    pub(super) fn load_photos_for_ids(
        &mut self,
        ids: &[&PersonId],
        app: &kinforge_app::Application,
        ctx: &egui::Context,
    ) {
        let wanted = &ids[..ids.len().min(MAX_PHOTO_CACHE)];
        self.photos.retain(|id, _| wanted.contains(&id));
        if let Some(id) = wanted
            .iter()
            .copied()
            .find(|id| !self.photos.contains_key(*id))
        {
            let photo = linked_photo(app, id, ctx);
            self.photos.insert(id.clone(), photo);
            ctx.request_repaint();
        }
    }
    pub(super) fn photo_texture(&self, id: &PersonId) -> Option<egui::TextureId> {
        self.photos
            .get(id)
            .and_then(Option::as_ref)
            .map(|photo| photo.texture.id())
    }
    fn pose(&self) -> CameraPose {
        CameraPose {
            yaw: self.yaw,
            pitch: self.pitch,
            pan: self.pan,
            zoom: self.zoom,
        }
    }
    fn apply_pose(&mut self, p: CameraPose) {
        self.yaw = p.yaw;
        self.pitch = p.pitch;
        self.pan = p.pan;
        self.zoom = p.zoom;
    }
    fn fly_to(&mut self, ctx: &egui::Context, to: CameraPose) {
        self.flight = Some(CameraFlight {
            from: self.pose(),
            to,
            start: ctx.input(|i| i.time),
        });
        ctx.request_repaint();
    }
    fn fit_animated(&mut self, ctx: &egui::Context) {
        self.fly_to(
            ctx,
            CameraPose {
                yaw: 0.35,
                pitch: -0.23,
                pan: egui::Vec2::ZERO,
                zoom: 1.,
            },
        );
    }
    pub(super) fn reset(&mut self) {
        self.flight = None;
        self.yaw = 0.35;
        self.pitch = -0.23;
        self.pan = egui::Vec2::ZERO;
        self.zoom = 1.;
    }
    #[allow(clippy::too_many_arguments)]
    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        g: &Graph,
        names: &HashMap<PersonId, String>,
        vitals: &HashMap<PersonId, String>,
        evidence: &HashMap<PersonId, (usize, usize)>,
        focal: &PersonId,
        direction: Direction,
        highlight: &HashSet<RelationshipId>,
        app: Option<&kinforge_app::Application>,
    ) -> Option<PersonId> {
        if let Some(app) = app {
            self.load_visible_photo(g, focal, app, ui.ctx());
        } else {
            self.photos.clear();
        }
        if let Some(flight) = self.flight {
            let (pose, done) = flight.sample(ui.input(|i| i.time));
            self.apply_pose(pose);
            if done {
                self.flight = None;
            } else {
                ui.ctx().request_repaint();
            }
        }
        if self.camera_open {
            let mut open = self.camera_open;
            egui::Window::new("3D camera controls")
                .id(egui::Id::new("tree_camera_window"))
                .default_pos(ui.cursor().min + egui::vec2(12., 44.))
                .constrain_to(ui.available_rect_before_wrap().shrink2(egui::vec2(0., 36.)))
                .open(&mut open)
                .default_width(350.)
                .max_height(300.)
                .vscroll(true)
                .show(ui.ctx(), |ui| {
                    ui.horizontal_wrapped(|ui| {
                        if ui
                            .add(
                                egui::Slider::new(
                                    &mut self.yaw,
                                    -std::f32::consts::PI..=std::f32::consts::PI,
                                )
                                .text("Orbit"),
                            )
                            .changed()
                        {
                            self.flight = None;
                        }
                        if ui
                            .add(egui::Slider::new(&mut self.pitch, -1.45..=1.45).text("Tilt"))
                            .changed()
                        {
                            self.flight = None;
                        }
                        if ui
                            .add(
                                egui::Slider::new(&mut self.zoom, 0.35..=12.)
                                    .logarithmic(true)
                                    .text("3D zoom"),
                            )
                            .changed()
                        {
                            self.flight = None;
                        }
                        if ui.button("Front").clicked() {
                            self.fly_to(
                                ui.ctx(),
                                CameraPose {
                                    yaw: 0.,
                                    pitch: 0.,
                                    pan: egui::Vec2::ZERO,
                                    zoom: self.zoom,
                                },
                            );
                        }
                        if ui.button("Oblique").clicked() {
                            self.fly_to(
                                ui.ctx(),
                                CameraPose {
                                    yaw: 0.6,
                                    pitch: -0.35,
                                    pan: egui::Vec2::ZERO,
                                    zoom: self.zoom,
                                },
                            );
                        }
                        if ui.button("Reset camera").clicked() {
                            self.fit_animated(ui.ctx());
                        }
                    });
                });
            self.camera_open = open;
        }
        let available = spatial_mesh::native_available(ui.ctx());
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(
                    available,
                    egui::Checkbox::new(&mut self.solid_mesh, "Native 3D"),
                )
                .changed()
            {
                self.mesh_status.store(0, Ordering::Release);
            }
            if self.solid_mesh && available {
                ui.label(match self.mesh_status.load(Ordering::Acquire) {
                    1 => "GPU active",
                    2 => "Native renderer unavailable; projected fallback",
                    _ => "Initializing native 3D",
                });
            }
            if direction == Direction::Family {
                ui.checkbox(&mut self.layered_family, "Adaptive layout")
                    .on_hover_text(
                    "Automatically stagger large sibling groups when the canvas is large enough. Both rows represent the same generation. Uncheck for classic rows.",
                );
            }
            if ui.selectable_label(self.camera_open, "Camera").clicked() {
                self.camera_open = !self.camera_open;
            }
            if ui.button("Fit tree").clicked() {
                self.fit_animated(ui.ctx());
            }
            ui.small("Drag to orbit | Shift-drag to pan | Wheel to zoom");
        });
        let solid = self.solid_mesh && available && self.mesh_status.load(Ordering::Acquire) != 2;
        let (area, response) = ui.allocate_exact_size(
            egui::vec2(
                ui.available_width().max(180.0),
                ui.available_height().max(1.0),
            ),
            egui::Sense::click_and_drag(),
        );
        if response.dragged() {
            self.flight = None;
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
        if response.hovered() {
            let wheel = ui.input(|i| i.smooth_scroll_delta.y);
            if wheel != 0. {
                self.flight = None;
                self.zoom = (self.zoom * (wheel * 0.0015).exp()).clamp(0.35, 12.);
            }
        }
        let layered = self.layered_family && area.width() >= 900. && area.height() >= 450.;
        let points = layout(g, direction, layered);
        let extent = points
            .values()
            .map(|p| (p.x * p.x + p.y * p.y + p.z * p.z).sqrt())
            .fold(1.0_f32, f32::max);
        let camera = extent * 2.8;
        // Fit the actual perspective-space bounds in both dimensions instead
        // of treating a wide family as if it were a square graph.
        let mut min_x = 0.0_f32;
        let mut max_x = 0.0_f32;
        let mut min_y = 0.0_f32;
        let mut max_y = 0.0_f32;
        for p in points.values() {
            let r = rotate(*p, self.yaw, self.pitch);
            let m = camera / (camera - r.z).max(camera * 0.25);
            min_x = min_x.min(r.x * m);
            max_x = max_x.max(r.x * m);
            min_y = min_y.min(r.y * m);
            max_y = max_y.max(r.y * m);
        }
        let half_x = ((max_x - min_x) * 0.5).max(0.65);
        let half_y = ((max_y - min_y) * 0.5).max(0.65);
        let scale = (area.width() * 0.40 / half_x)
            .min(area.height() * 0.32 / half_y)
            .min(area.width().min(area.height()) * 0.25)
            * self.zoom;
        let pan = self.pan - egui::vec2((min_x + max_x) * 0.5, -(min_y + max_y) * 0.5) * scale;
        let base_radius = if layered {
            (area.width().min(area.height()) * 0.037).clamp(12., 29.)
        } else {
            (area.width().min(area.height()) * 0.031).clamp(12., 25.)
        };
        let mut rotated = HashMap::new();
        let mut projected = HashMap::new();
        let mut order = Vec::new();
        for (id, p) in points {
            let p = rotate(p, self.yaw, self.pitch);
            let (position, magnification) = project(p, area, scale, camera, pan);
            rotated.insert(id.clone(), [p.x, p.y, p.z]);
            projected.insert(id.clone(), (position, magnification));
            order.push((id, p.z));
        }
        order.sort_by(|a, b| {
            a.1.total_cmp(&b.1)
                .then_with(|| a.0.as_str().cmp(&b.0.as_str()))
        });
        let painter = ui.painter_at(area);
        // A low-cost, smoothly shaded studio background, independent of GPU mesh
        // availability. The mesh is only a visual surface, never evidence.
        let mut backdrop = egui::Mesh::default();
        let rings = 12usize;
        let spokes = 40usize;
        let c = area.center();
        let radius = area.size().length() * 0.55;
        for i in 0..=rings {
            let t = i as f32 / rings as f32;
            let fade = t.sqrt();
            let color = egui::Color32::from_rgb(
                (27. - 15. * fade) as u8,
                (46. - 25. * fade) as u8,
                (62. - 34. * fade) as u8,
            );
            for j in 0..spokes {
                let angle = TAU * j as f32 / spokes as f32;
                backdrop
                    .colored_vertex(c + egui::vec2(angle.cos(), angle.sin()) * radius * t, color);
            }
        }
        for i in 0..rings {
            for j in 0..spokes {
                let a = (i * spokes + j) as u32;
                let b = (i * spokes + (j + 1) % spokes) as u32;
                let d = ((i + 1) * spokes + j) as u32;
                let e = ((i + 1) * spokes + (j + 1) % spokes) as u32;
                backdrop.add_triangle(a, b, d);
                backdrop.add_triangle(b, e, d);
            }
        }
        painter.add(egui::Shape::mesh(backdrop));
        // A subtle camera-aligned spatial reference grid is drawn behind meshes.
        // It is a coordinate aid, not historical geography or additional family data.
        let grid_color = egui::Color32::from_rgb(29, 45, 59);
        for index in -6..=6 {
            let k = index as f32 * extent / 6.;
            let points = [
                (
                    Point {
                        x: k,
                        y: -extent * 0.65,
                        z: -extent,
                    },
                    Point {
                        x: k,
                        y: -extent * 0.65,
                        z: extent,
                    },
                ),
                (
                    Point {
                        x: -extent,
                        y: -extent * 0.65,
                        z: k,
                    },
                    Point {
                        x: extent,
                        y: -extent * 0.65,
                        z: k,
                    },
                ),
            ];
            for (a, b) in points {
                let a = project(rotate(a, self.yaw, self.pitch), area, scale, camera, pan).0;
                let b = project(rotate(b, self.yaw, self.pitch), area, scale, camera, pan).0;
                painter.line_segment([a, b], egui::Stroke::new(1_f32, grid_color));
            }
        }
        let cards: HashMap<_, _> = order
            .iter()
            .map(|(id, _)| {
                let (_, m) = projected[id];
                let radius =
                    (base_radius * m * self.zoom.sqrt()).clamp(7., 30.) / (scale * m).max(0.001);
                (
                    id.clone(),
                    spatial_mesh::IdentityCard::portrait(rotated[id], radius),
                )
            })
            .collect();
        let mut mesh = spatial_mesh::Mesh::default();
        let rgb = |c: egui::Color32| {
            [
                c.r() as f32 / 255.,
                c.g() as f32 / 255.,
                c.b() as f32 / 255.,
            ]
        };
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
                let emphasized = highlight.contains(&relationship.id);
                let thickness = if emphasized {
                    3.5
                } else if relationship.rel_type == RelationshipType::Spouse {
                    2.8
                } else {
                    2.0
                };
                let from = rotated[&relationship.person1_id];
                let to = rotated[&relationship.person2_id];
                for (start, end) in link_intervals(&relationship.rel_type, emphasized) {
                    if solid {
                        let interpolate =
                            |t: f32| std::array::from_fn(|i| from[i] + (to[i] - from[i]) * t);
                        mesh.link(
                            interpolate(start),
                            interpolate(end),
                            thickness * 0.7 / scale.max(0.001),
                            rgb(color),
                        );
                    } else {
                        painter.line_segment(
                            [a.lerp(*b, start), a.lerp(*b, end)],
                            egui::Stroke::new(thickness, color),
                        );
                    }
                }
            }
        }
        if solid {
            for (id, _) in &order {
                let color = if id == focal {
                    [0.95, 0.68, 0.27]
                } else {
                    [0.23, 0.66, 0.79]
                };
                mesh.identity_card(cards[id], color);
            }
        }
        let mesh_layer = solid.then(|| painter.add(egui::Shape::Noop));
        let click = response
            .clicked()
            .then(|| response.interact_pointer_pos())
            .flatten();
        let hover = response.hover_pos();
        let card_rects: Vec<_> = order
            .iter()
            .map(|(id, _)| {
                let card = cards[id];
                let mut bounds = egui::Rect::NOTHING;
                for corner in card.corners() {
                    bounds.extend_with(project_card_point(corner, area, scale, camera, pan));
                }
                (id.clone(), bounds)
            })
            .collect();
        // Far-to-near fallback painting. Near-first hit tests avoid selecting
        // a hidden individual when two projected nodes coincide.
        if !solid {
            for (id, rect) in &card_rects {
                let color = if id == focal {
                    egui::Color32::from_rgb(255, 193, 87)
                } else {
                    egui::Color32::from_rgb(78, 174, 196)
                };
                painter.rect_filled(
                    rect.translate(egui::vec2(1.5, 2.5)),
                    4.,
                    egui::Color32::from_black_alpha(140),
                );
                painter.rect(
                    *rect,
                    4.,
                    egui::Color32::from_rgb(24, 40, 52),
                    egui::Stroke::new(1.5_f32, color),
                    egui::StrokeKind::Inside,
                );
            }
        }
        // Screen-aligned identity text and photographs sit on the front of the native
        // depth-tested nodes. Never paint a rear identity across a nearer node.
        for (i, (id, rect)) in card_rects.iter().enumerate() {
            let radius = rect.width().min(rect.height()) * 0.5;
            if radius < 10.
                || !area.contains(rect.center())
                || card_rects[i + 1..]
                    .iter()
                    .any(|(_, front)| front.intersects(*rect))
            {
                continue;
            }
            let at = project_card_point(cards[id].front(), area, scale, camera, pan);
            let ring = if id == focal {
                egui::Color32::from_rgb(239, 196, 109)
            } else {
                egui::Color32::from_rgb(132, 201, 220)
            };
            let face = egui::Rect::from_center_size(at, egui::vec2(radius * 1.72, radius * 1.45));
            painter.rect_stroke(
                face,
                3.,
                egui::Stroke::new(1_f32, ring),
                egui::StrokeKind::Inside,
            );
            if let Some(photo) = self.photos.get(id).and_then(Option::as_ref) {
                // Square inset retains the entire linked photograph.
                let inset = egui::Rect::from_center_size(at, egui::Vec2::splat(radius * 1.05));
                painter.image(
                    photo.texture.id(),
                    inset,
                    egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                    egui::Color32::WHITE,
                );
            } else {
                painter.text(
                    at,
                    egui::Align2::CENTER_CENTER,
                    initials(names.get(id).map(String::as_str).unwrap_or("?")),
                    egui::FontId::proportional((radius * 0.78).clamp(9., 23.)),
                    egui::Color32::from_rgb(224, 237, 245),
                );
            }
        }
        let hit_card = |p: egui::Pos2| {
            if solid {
                return order
                    .iter()
                    .filter_map(|(id, _)| {
                        card_hit(p, area, scale, camera, pan, cards[id])
                            .map(|distance| (id, distance))
                    })
                    .min_by(|a, b| {
                        a.1.total_cmp(&b.1)
                            .then_with(|| a.0.as_str().cmp(&b.0.as_str()))
                    })
                    .map(|(id, _)| id.clone());
            }
            card_rects
                .iter()
                .rev()
                .find(|(_, r)| r.contains(p))
                .map(|(id, _)| id.clone())
        };
        let mut selected = click.and_then(hit_card);
        let mut hovered = hover.and_then(hit_card);
        // Give the focal individual priority, then nearest visible nodes.
        // Labels may move around a node but never cover another label or card.
        let mut priority: Vec<_> = card_rects.iter().rev().collect();
        priority.sort_by_key(|(id, _)| id != focal);
        let mut labels = Vec::new();
        let mut label_hits = Vec::new();
        let mut label_solids = Vec::new();
        let label_depth = solid
            .then(|| {
                foreground_label_z(
                    camera,
                    scale,
                    cards
                        .values()
                        .map(|card| card.front()[2])
                        .fold(-camera, f32::max),
                )
            })
            .flatten();
        for (id, rect) in priority {
            if !area.intersects(*rect) {
                continue;
            }
            let (_, m) = projected[id];
            if id != focal && hovered.as_ref() != Some(id) && !order_visible(g, m) {
                continue;
            }
            let name = names
                .get(id)
                .map(String::as_str)
                .unwrap_or("Missing record");
            let text = painter.layout(
                name.to_owned(),
                egui::FontId::proportional(
                    (if layered { 16. } else { 15. } * m)
                        .clamp(12., if layered { 19. } else { 18. }),
                ),
                egui::Color32::WHITE,
                178.,
            );
            let role = direct_role(g, focal, id);
            let mut detail_text = match (role, vitals.get(id).filter(|s| !s.is_empty())) {
                (Some((role, _)), Some(vitals)) => format!("{role}\n{vitals}"),
                (Some((role, _)), None) => role.to_owned(),
                (None, Some(vitals)) => vitals.clone(),
                (None, None) => String::new(),
            };
            if let Some((total, unresolved)) = evidence.get(id) {
                detail_text.push_str(&format!("\n{total} claims / {unresolved} unresolved"));
            }
            let detail = (!detail_text.is_empty()).then(|| {
                painter.layout(
                    detail_text,
                    egui::FontId::proportional(12.),
                    egui::Color32::from_rgb(185, 207, 222),
                    178.,
                )
            });
            let compact = text.size() + egui::vec2(28., 15.);
            let rich = detail
                .as_ref()
                .map(|d| egui::vec2(compact.x.max(d.size().x + 28.), compact.y + d.size().y + 5.));
            let (label, show_detail) = if let Some(label) =
                rich.and_then(|size| place_label(*rect, size, area, &labels, &card_rects))
            {
                (label, true)
            } else if let Some(label) = place_label(*rect, compact, area, &labels, &card_rects) {
                (label, false)
            } else {
                continue;
            };
            let anchor = label.center();
            let toward = anchor - rect.center();
            if toward.length() > 0.01 {
                let start = rect.center() + toward.normalized() * rect.width() * 0.5;
                let end = egui::pos2(
                    start.x.clamp(label.left(), label.right()),
                    start.y.clamp(label.top(), label.bottom()),
                );
                painter.line_segment(
                    [start, end],
                    egui::Stroke::new(1_f32, egui::Color32::from_rgb(105, 140, 159)),
                );
            }
            labels.push(label);
            label_hits.push((id.clone(), label));
            let focused = id == focal;
            let accent = role
                .map(|(_, color)| color)
                .unwrap_or(egui::Color32::from_rgb(105, 165, 191));
            let fill = if focused {
                egui::Color32::from_rgb(54, 44, 30)
            } else {
                egui::Color32::from_rgb(23, 36, 49)
            };
            let edge = if focused {
                egui::Color32::from_rgb(220, 177, 99)
            } else {
                accent.gamma_multiply(0.75)
            };
            if let Some(front_z) = label_depth {
                let m = (camera / (camera - front_z).max(camera * 0.25)).clamp(0.25, 4.);
                let pixels_per_unit = (scale * m).max(0.001);
                let delta = label.center() - area.center() - pan;
                let front = [
                    delta.x / pixels_per_unit,
                    -delta.y / pixels_per_unit,
                    front_z,
                ];
                let plate = spatial_mesh::IdentityCard::nameplate(
                    front,
                    label.width() * 0.5 / pixels_per_unit,
                    label.height() * 0.5 / pixels_per_unit,
                    2. / pixels_per_unit,
                    5. / pixels_per_unit,
                );
                mesh.plaque(plate, rgb(fill), rgb(edge));
                label_solids.push((id.clone(), plate));
                // Readable type remains a screen-aligned overlay on the solid front.
                painter.rect_stroke(
                    label,
                    5.,
                    egui::Stroke::new(1_f32, edge),
                    egui::StrokeKind::Inside,
                );
            } else {
                painter.rect_filled(
                    label.translate(egui::vec2(2., 4.)),
                    8.,
                    egui::Color32::from_black_alpha(90),
                );
                painter.rect(
                    label,
                    8.,
                    fill,
                    egui::Stroke::new(1_f32, edge),
                    egui::StrokeKind::Inside,
                );
            }
            painter.rect_filled(
                egui::Rect::from_min_size(
                    label.min + egui::vec2(2., 5.),
                    egui::vec2(3., label.height() - 10.),
                ),
                1.5,
                accent,
            );
            let y = text.size().y;
            painter.galley(label.min + egui::vec2(13., 7.), text, egui::Color32::WHITE);
            if show_detail {
                if let Some(detail) = detail {
                    painter.galley(
                        label.min + egui::vec2(13., y + 11.),
                        detail,
                        egui::Color32::from_rgb(185, 207, 222),
                    );
                }
            }
        }
        if let Some(layer) = mesh_layer {
            painter.set(
                layer,
                spatial_mesh::callback(
                    mesh,
                    spatial_mesh::Camera {
                        scale,
                        distance: camera,
                        pan,
                        size: area.size(),
                    },
                    area,
                    self.mesh_status.clone(),
                    ui.ctx().clone(),
                ),
            );
        }
        let hit_label = |p: egui::Pos2| {
            if label_depth.is_some() {
                label_solids
                    .iter()
                    .filter_map(|(id, plate)| {
                        card_hit(p, area, scale, camera, pan, *plate).map(|depth| (id, depth))
                    })
                    .min_by(|a, b| a.1.total_cmp(&b.1))
                    .map(|(id, _)| id.clone())
            } else {
                label_hits
                    .iter()
                    .find(|(_, r)| r.contains(p))
                    .map(|(id, _)| id.clone())
            }
        };
        if selected.is_none() {
            selected = click.and_then(hit_label);
        }
        if hovered.is_none() {
            hovered = hover.and_then(hit_label);
        }
        painter.text(
            area.left_bottom() + egui::vec2(12., -10.),
            egui::Align2::LEFT_BOTTOM,
            format!(
                "{} individuals  |  {} recorded links  |  {} labels",
                order.len(),
                g.edges.len(),
                labels.len()
            ),
            egui::FontId::proportional(11.),
            egui::Color32::from_rgb(194, 213, 226),
        );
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
            let photo_note = self
                .photos
                .get(&id)
                .and_then(Option::as_ref)
                .map(|p| format!("Linked photograph: {}", p.title))
                .unwrap_or_else(|| "No preserved linked photograph displayed".into());
            let dates = vitals
                .get(&id)
                .map(String::as_str)
                .unwrap_or("No recorded vital dates");
            response.on_hover_text(format!(
                "{}\n{dates}\n{photo_note}\n{}",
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

/// Direct recorded relationships only; never imply a relationship from layout.
fn direct_role(
    g: &Graph,
    focal: &PersonId,
    id: &PersonId,
) -> Option<(&'static str, egui::Color32)> {
    if id == focal {
        return Some(("Focal individual", egui::Color32::from_rgb(239, 196, 109)));
    }
    let mut matches = g.edges.iter().filter(|r| {
        (&r.person1_id == focal && &r.person2_id == id)
            || (&r.person2_id == focal && &r.person1_id == id)
    });
    let first = matches.next()?;
    if matches.any(|r| {
        r.rel_type != first.rel_type || relation_label(r, focal) != relation_label(first, focal)
    }) {
        return Some((
            "Multiple recorded links",
            egui::Color32::from_rgb(170, 190, 210),
        ));
    }
    Some((
        relation_label(first, focal),
        relationship_color(&first.rel_type),
    ))
}

/// Different line patterns complement color rather than implying certainty.
fn link_intervals(kind: &RelationshipType, highlighted: bool) -> Vec<(f32, f32)> {
    if highlighted
        || matches!(
            kind,
            RelationshipType::ParentChild | RelationshipType::Spouse | RelationshipType::Sibling
        )
    {
        return vec![(0., 1.)];
    }
    (0..8)
        .map(|i| (i as f32 / 8., (i as f32 + 0.68) / 8.))
        .collect()
}

fn place_label(
    node: egui::Rect,
    size: egui::Vec2,
    area: egui::Rect,
    labels: &[egui::Rect],
    nodes: &[(PersonId, egui::Rect)],
) -> Option<egui::Rect> {
    let center = node.center();
    let candidates = [
        egui::pos2(center.x - size.x / 2., node.bottom() + 8.),
        egui::pos2(center.x - size.x / 2., node.top() - size.y - 8.),
        egui::pos2(node.right() + 8., center.y - size.y / 2.),
        egui::pos2(node.left() - size.x - 8., center.y - size.y / 2.),
        egui::pos2(node.right() + 8., node.bottom() + 8.),
        egui::pos2(node.left() - size.x - 8., node.bottom() + 8.),
        egui::pos2(node.right() + 8., node.top() - size.y - 8.),
        egui::pos2(node.left() - size.x - 8., node.top() - size.y - 8.),
    ];
    candidates
        .into_iter()
        .map(|pos| egui::Rect::from_min_size(pos, size))
        .find(|r| {
            area.shrink(4.).contains_rect(*r)
                && !labels.iter().any(|l| l.expand(3.).intersects(*r))
                && !nodes.iter().any(|(_, n)| n.expand(3.).intersects(*r))
        })
}
fn order_visible(g: &Graph, m: f32) -> bool {
    g.levels.iter().map(Vec::len).sum::<usize>() <= 70 || m > 1.15
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn generation_layout_keeps_immediate_groups_and_extended_people_distinct() {
        let people: Vec<_> = (0..9).map(|_| Person::new(Sex::Unknown)).collect();
        let id = |i: usize| people[i].id.clone();
        let edge = |kind, a, b| Relationship::new(kind, id(a), id(b));
        let links = vec![
            edge(RelationshipType::ParentChild, 1, 0),
            edge(RelationshipType::ParentChild, 1, 2),
            edge(RelationshipType::Spouse, 0, 3),
            edge(RelationshipType::ParentChild, 0, 4),
            edge(RelationshipType::ParentChild, 5, 4),
            edge(RelationshipType::ParentChild, 3, 6),
            edge(RelationshipType::Godparent, 0, 7),
        ];
        for direction in [Direction::Family, Direction::Extended] {
            let g = graph(&id(0), &links, &people, direction, usize::MAX);
            let points = layout(&g, direction, true);
            assert_eq!(points.len(), 8);
            let distinct: HashSet<_> = points
                .values()
                .map(|p| (p.x.to_bits(), p.y.to_bits(), p.z.to_bits()))
                .collect();
            assert_eq!(distinct.len(), points.len());
            assert!(points[&id(1)].y > points[&id(0)].y);
            assert!(points[&id(4)].y < points[&id(0)].y);
            assert_eq!(points[&id(2)].y, points[&id(0)].y);
        }
    }

    #[test]
    fn direct_card_roles_are_directional_and_do_not_infer_indirect_links() {
        let root = PersonId::new();
        let parent = PersonId::new();
        let child = PersonId::new();
        let unknown = PersonId::new();
        let mut g = Graph {
            levels: vec![],
            edges: vec![
                Relationship::new(RelationshipType::ParentChild, parent.clone(), root.clone()),
                Relationship::new(
                    RelationshipType::AdoptiveParent,
                    root.clone(),
                    child.clone(),
                ),
                Relationship::new(RelationshipType::Sibling, child.clone(), unknown.clone()),
            ],
            truncated: false,
        };
        assert_eq!(direct_role(&g, &root, &root).unwrap().0, "Focal individual");
        assert_eq!(
            direct_role(&g, &root, &parent).unwrap().0,
            "Biological parent"
        );
        assert_eq!(direct_role(&g, &root, &child).unwrap().0, "Adopted child");
        assert!(direct_role(&g, &root, &unknown).is_none());
        g.edges.push(Relationship::new(
            RelationshipType::Godparent,
            root.clone(),
            child.clone(),
        ));
        assert_eq!(
            direct_role(&g, &root, &child).unwrap().0,
            "Multiple recorded links"
        );
    }

    #[test]
    fn link_patterns_preserve_recorded_type_and_highlight() {
        for kind in [
            RelationshipType::ParentChild,
            RelationshipType::Spouse,
            RelationshipType::Sibling,
        ] {
            assert_eq!(link_intervals(&kind, false), vec![(0., 1.)]);
        }
        for kind in [
            RelationshipType::AdoptiveParent,
            RelationshipType::StepParent,
            RelationshipType::Foster,
            RelationshipType::Godparent,
            RelationshipType::HalfSibling,
        ] {
            let segments = link_intervals(&kind, false);
            assert_eq!(segments.len(), 8);
            assert!(segments.iter().all(|(a, b)| *a >= 0. && *b <= 1. && a < b));
            assert!(segments.windows(2).all(|w| w[0].1 < w[1].0));
            assert_eq!(link_intervals(&kind, true), vec![(0., 1.)]);
        }
    }

    #[test]
    fn identity_thumbnail_retains_aspect_and_rejects_non_images() {
        use image::ImageEncoder;
        let data = vec![255u8; 32 * 16 * 3];
        let mut bytes = Vec::new();
        image::codecs::png::PngEncoder::new(&mut bytes)
            .write_image(&data, 32, 16, image::ExtendedColorType::Rgb8)
            .unwrap();
        let thumb = photo_thumbnail(&bytes).unwrap();
        assert_eq!(thumb.size, [128, 128]);
        assert_eq!(thumb.pixels[0], egui::Color32::from_rgb(26, 40, 51));
        assert_eq!(thumb.pixels[64 * 128 + 64], egui::Color32::WHITE);
        assert!(photo_thumbnail(b"document").is_err());
        assert_eq!(initials("Charlotte Newport"), "CN");
    }
    #[test]
    fn node_photographs_require_explicit_person_link_and_photo_type() {
        use image::ImageEncoder;
        let app = kinforge_app::Application::open_in_memory().unwrap();
        let person = app
            .add_person(Some("Example"), None, Sex::Unknown, None)
            .unwrap();
        let other = app
            .add_person(Some("Other"), None, Sex::Unknown, None)
            .unwrap();
        let mut bytes = Vec::new();
        image::codecs::png::PngEncoder::new(&mut bytes)
            .write_image(&[200, 80, 30], 1, 1, image::ExtendedColorType::Rgb8)
            .unwrap();
        let attach = |title: &str, kind: MediaType, owner: &PersonId| {
            let media = app.add_media(title, kind, None, None, None, None).unwrap();
            let original = kinforge_storage::originals::ManagedOriginal::new(
                media.id.clone(),
                "fixture.png".into(),
                bytes.clone(),
            )
            .unwrap();
            app.database().insert_original(&original).unwrap();
            app.database()
                .insert_media_link(&MediaLink::new(
                    media.id,
                    MediaEntityType::Person,
                    owner.as_str(),
                ))
                .unwrap();
        };
        attach("Unrelated photograph", MediaType::Photo, &other.id);
        attach("Document scan", MediaType::Document, &person.id);
        let ctx = egui::Context::default();
        assert!(linked_photo(&app, &person.id, &ctx).is_none());
        attach("Explicitly linked photograph", MediaType::Photo, &person.id);
        let photo = linked_photo(&app, &person.id, &ctx).unwrap();
        assert_eq!(photo.title, "Explicitly linked photograph");
        assert_eq!(photo.texture.size(), [128, 128]);
    }
    #[test]
    fn large_sibling_groups_pack_in_two_spatial_rows_without_dropping_nodes() {
        for count in 6..=300 {
            let pts: Vec<_> = (0..count).map(|i| child_position(i, count, true)).collect();
            for i in 0..count {
                assert!(pts[i].x.is_finite() && pts[i].y.is_finite() && pts[i].z.is_finite());
                assert!(pts[..i]
                    .iter()
                    .all(|p| p.x != pts[i].x || p.y != pts[i].y || p.z != pts[i].z));
            }
            assert!(pts[0].z != pts[count - 1].z);
            let classic = child_position(count - 1, count, false);
            assert_eq!(classic.y, -1.65);
            assert_eq!(classic.z, 0.);
            assert!(pts.iter().map(|p| p.x.abs()).fold(0., f32::max) < classic.x.abs());
        }
    }
    #[test]
    fn flight_uses_shortest_orbit_and_exact_endpoints() {
        let from = CameraPose {
            yaw: 3.1,
            pitch: 0.,
            pan: egui::Vec2::ZERO,
            zoom: 1.,
        };
        let to = CameraPose {
            yaw: -3.1,
            pitch: 1.,
            pan: egui::vec2(50., 20.),
            zoom: 4.,
        };
        let f = CameraFlight {
            from,
            to,
            start: 10.,
        };
        let (mid, done) = f.sample(10.18);
        assert!(!done && mid.yaw.abs() > 3. && (mid.zoom - 2.).abs() < 1e-4);
        assert!((mid.pitch - 0.5).abs() < 1e-4);
        let (end, done) = f.sample(10.5);
        assert!(done && end.yaw == to.yaw && end.pan == to.pan && end.zoom == to.zoom);
    }
    #[test]
    fn foreground_labels_clear_scene_depth_or_use_readable_fallback() {
        let front = foreground_label_z(8., 100., 2.).unwrap();
        assert!(front > 2.03 && front <= 8. * 0.74);
        assert!(foreground_label_z(8., 100., 5.9).is_none());
        assert!(foreground_label_z(8., 0., 2.).is_none());
    }

    #[test]
    fn native_ray_picks_actual_front_surface_and_respects_pan() {
        let area = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800., 600.));
        let pan = egui::vec2(35., -20.);
        let pointer = area.center() + pan;
        let near = spatial_mesh::IdentityCard::portrait([0., 0., 2.], 0.6);
        let far = spatial_mesh::IdentityCard::portrait([0., 0., 0.], 0.8);
        let a = card_hit(pointer, area, 100., 8., pan, near).unwrap();
        let b = card_hit(pointer, area, 100., 8., pan, far).unwrap();
        assert!((a - 5.88).abs() < 1e-5);
        assert!(a < b);
        assert!(card_hit(pointer + egui::vec2(130., 0.), area, 100., 8., pan, near).is_none());
        let off = spatial_mesh::IdentityCard::portrait([1.5, -0.8, 1.], 0.35);
        let projected = project_card_point(off.front(), area, 100., 8., pan);
        assert!(card_hit(projected, area, 100., 8., pan, off).is_some());
    }
    #[test]
    fn label_placement_avoids_nodes_and_existing_labels() {
        let area = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400., 300.));
        let node = egui::Rect::from_center_size(area.center(), egui::vec2(20., 20.));
        let other =
            egui::Rect::from_center_size(area.center() + egui::vec2(0., 40.), egui::vec2(70., 24.));
        let nodes = vec![(PersonId::new(), node), (PersonId::new(), other)];
        let label = place_label(node, egui::vec2(80., 26.), area, &[], &nodes).unwrap();
        assert!(label.bottom() < node.top());
        let next = place_label(node, egui::vec2(80., 26.), area, &[label], &nodes).unwrap();
        assert!(!next.intersects(label));
        assert!(!next.intersects(other));
    }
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
