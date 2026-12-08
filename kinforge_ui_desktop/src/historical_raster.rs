use eframe::egui;
use sha2::{Digest, Sha256};
use std::{
    io::Read,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, PartialEq)]
struct Layer {
    name: String,
    from: i32,
    to: i32,
    provenance: String,
    file: String,
    sha: String,
    // Geographic outer pixel-edge corners: top left, top right, bottom left, bottom right.
    corners: [(f64, f64); 4], // latitude, longitude
}
fn parse_manifest(text: &str) -> Result<Vec<Layer>, String> {
    let mut layers = Vec::new();
    let mut names = std::collections::HashSet::new();
    for (i, line) in text.trim_start_matches('\u{feff}').lines().enumerate() {
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        let f: Vec<_> = line.split('\t').collect();
        let bad = || format!("Invalid historical raster manifest row {}", i + 1);
        if f.len() != 9 || f[0].trim().is_empty() || f[3].trim().is_empty() || layers.len() >= 128 {
            return Err(bad());
        }
        if !names.insert(f[0].trim().to_lowercase()) {
            return Err(bad());
        }
        let from = f[1].parse::<i32>().map_err(|_| bad())?;
        let to = f[2].parse::<i32>().map_err(|_| bad())?;
        if from > to || !(-9999..=9999).contains(&from) || !(-9999..=9999).contains(&to) {
            return Err(bad());
        }
        let file = f[4];
        if file.is_empty()
            || file.len() > 200
            || !file
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b" ._-".contains(&b))
            || file.starts_with('.')
            || file.ends_with(['.', ' '])
            || !matches!(
                Path::new(file)
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(str::to_ascii_lowercase)
                    .as_deref(),
                Some("png" | "jpg" | "jpeg")
            )
        {
            return Err(bad());
        }
        let sha = f[5];
        if sha.len() != 64 || !sha.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(bad());
        }
        let point = |s: &str| -> Result<(f64, f64), String> {
            let (lon, lat) = s.split_once(',').ok_or_else(bad)?;
            let lon = lon.parse::<f64>().map_err(|_| bad())?;
            let lat = lat.parse::<f64>().map_err(|_| bad())?;
            if !(-180.0..=180.0).contains(&lon) || !(-90.0..=90.0).contains(&lat) {
                return Err(bad());
            }
            Ok((lat, lon))
        };
        let a = point(f[6])?;
        let b = point(f[7])?;
        let c = point(f[8])?;
        let d = (b.0 + c.0 - a.0, b.1 + c.1 - a.1);
        let corners = [a, b, c, d];
        let min = corners.iter().map(|p| p.1).fold(f64::INFINITY, f64::min);
        let max = corners
            .iter()
            .map(|p| p.1)
            .fold(f64::NEG_INFINITY, f64::max);
        let det = (b.1 - a.1) * (c.0 - a.0) - (b.0 - a.0) * (c.1 - a.1);
        if !(-90.0..=90.0).contains(&d.0)
            || !(-180.0..=180.0).contains(&d.1)
            || max - min >= 180.
            || det.abs() < 1e-12
        {
            return Err(bad());
        }
        layers.push(Layer {
            name: f[0].into(),
            from,
            to,
            provenance: f[3].into(),
            file: file.into(),
            sha: sha.to_ascii_lowercase(),
            corners,
        });
    }
    Ok(layers)
}
fn read_bounded(path: &Path, limit: u64) -> Result<Vec<u8>, String> {
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    if !file.metadata().map_err(|e| e.to_string())?.is_file() {
        return Err("Not a regular file".into());
    }
    let mut bytes = Vec::new();
    file.take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > limit {
        return Err("Historical raster package exceeds file limit".into());
    }
    Ok(bytes)
}
fn verified_image(directory: &Path, layer: &Layer) -> Result<egui::ColorImage, String> {
    let root = directory.canonicalize().map_err(|e| e.to_string())?;
    let path = root
        .join(&layer.file)
        .canonicalize()
        .map_err(|e| e.to_string())?;
    if path.parent() != Some(root.as_path()) {
        return Err("Raster path escapes package".into());
    }
    let bytes = read_bounded(&path, 32 * 1024 * 1024)?;
    if format!("{:x}", Sha256::digest(&bytes)) != layer.sha {
        return Err("Historical image checksum mismatch".into());
    }
    let format = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        image::ImageFormat::Png
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        image::ImageFormat::Jpeg
    } else {
        return Err("Expected PNG or JPEG historical raster".into());
    };
    let mut reader = image::ImageReader::with_format(std::io::Cursor::new(&bytes), format);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    limits.max_alloc = Some(96 * 1024 * 1024);
    reader.limits(limits);
    let decoded = reader.decode().map_err(|e| e.to_string())?.to_rgba8();
    Ok(egui::ColorImage::from_rgba_unmultiplied(
        [decoded.width() as usize, decoded.height() as usize],
        decoded.as_raw(),
    ))
}
fn globe_mesh(
    layer: &Layer,
    texture: egui::TextureId,
    opacity: f32,
    project: &impl Fn(f64, f64) -> Option<egui::Pos2>,
) -> egui::Mesh {
    let [a, b, c, _] = layer.corners;
    let subdivisions = |p: (f64, f64), q: (f64, f64)| {
        ((p.0 - q.0).abs().max((p.1 - q.1).abs()) / 0.5)
            .ceil()
            .clamp(4., 128.) as usize
    };
    let nx = subdivisions(a, b);
    let ny = subdivisions(a, c);
    let color = egui::Color32::from_white_alpha((255.0 * opacity.clamp(0., 1.)).round() as u8);
    let mut mesh = egui::Mesh::with_texture(texture);
    let mut grid = Vec::with_capacity((nx + 1) * (ny + 1));
    for y in 0..=ny {
        for x in 0..=nx {
            let u = x as f64 / nx as f64;
            let v = y as f64 / ny as f64;
            let lat = a.0 + u * (b.0 - a.0) + v * (c.0 - a.0);
            let lon = a.1 + u * (b.1 - a.1) + v * (c.1 - a.1);
            let vertex = project(lat, lon)
                .filter(|p| p.x.is_finite() && p.y.is_finite())
                .map(|pos| {
                    let id = mesh.vertices.len() as u32;
                    mesh.vertices.push(egui::epaint::Vertex {
                        pos,
                        uv: egui::pos2(u as f32, v as f32),
                        color,
                    });
                    id
                });
            grid.push(vertex);
        }
    }
    for y in 0..ny {
        for x in 0..nx {
            let i = y * (nx + 1) + x;
            for triangle in [[i, i + 1, i + nx + 1], [i + nx + 1, i + 1, i + nx + 2]] {
                if let [Some(a), Some(b), Some(c)] = triangle.map(|i| grid[i]) {
                    mesh.indices.extend([a, b, c]);
                }
            }
        }
    }
    mesh
}

fn layer_contains(l: &Layer, lat: f64, lon: f64) -> bool {
    let [a, b, c, _] = l.corners;
    let u = (b.1 - a.1, b.0 - a.0);
    let v = (c.1 - a.1, c.0 - a.0);
    let p = (lon - a.1, lat - a.0);
    let det = u.0 * v.1 - u.1 * v.0;
    let x = (p.0 * v.1 - p.1 * v.0) / det;
    let y = (u.0 * p.1 - u.1 * p.0) / det;
    (-1e-9..=1. + 1e-9).contains(&x) && (-1e-9..=1. + 1e-9).contains(&y)
}
fn layer_area(l: &Layer) -> f64 {
    let [a, b, c, _] = l.corners;
    ((b.1 - a.1) * (c.0 - a.0) - (b.0 - a.0) * (c.1 - a.1)).abs()
}
fn enclosing_layers(layers: &[Layer], index: usize) -> Vec<usize> {
    let l = &layers[index];
    let mut result: Vec<_> = layers
        .iter()
        .enumerate()
        .filter(|(i, other)| {
            *i != index
                && layer_area(other) > layer_area(l)
                && l.corners
                    .iter()
                    .all(|&(lat, lon)| layer_contains(other, lat, lon))
        })
        .map(|(i, _)| i)
        .collect();
    result.sort_by(|&a, &b| layer_area(&layers[a]).total_cmp(&layer_area(&layers[b])));
    result.truncate(2);
    result.reverse();
    result
}
#[derive(Default)]
pub(super) struct Rasters {
    underlays: Vec<(usize, egui::TextureHandle)>,
    directory: Option<PathBuf>,
    layers: Vec<Layer>,
    selected: Option<usize>,
    image: Option<egui::TextureHandle>,
    error: Option<String>,
    opacity: f32,
    modern: bool,
}
impl Rasters {
    pub(super) fn configure(&mut self, reference: &Path) {
        self.directory = reference.parent().map(|p| p.join("historical-rasters"));
        self.reload();
    }
    pub(super) fn configure_modern(&mut self, reference: &Path) {
        self.modern = true;
        self.directory = reference.parent().map(|p| p.join("modern-rasters"));
        self.reload();
    }
    pub(super) fn select_first_modern(&mut self, ctx: &egui::Context) {
        if self.modern && self.selected.is_none() && !self.layers.is_empty() {
            self.select(Some(0), ctx);
        }
    }
    fn reload(&mut self) {
        self.layers.clear();
        self.selected = None;
        self.image = None;
        self.underlays.clear();
        self.error = None;
        self.opacity = if self.modern { 1. } else { 0.65 };
        let Some(root) = &self.directory else {
            return;
        };
        let path = root.join("manifest.tsv");
        if !path.exists() {
            return;
        }
        let result = read_bounded(&path, 128 * 1024)
            .and_then(|b| String::from_utf8(b).map_err(|e| e.to_string()))
            .and_then(|s| parse_manifest(&s));
        match result {
            Ok(l) => self.layers = l,
            Err(e) => self.error = Some(e),
        }
    }
    /// Load the exact requested layer; used by the UI and native QA.
    pub(super) fn select(&mut self, index: Option<usize>, ctx: &egui::Context) {
        self.selected = None;
        self.image = None;
        self.underlays.clear();
        self.error = None;
        if let Some(i) = index {
            if let (Some(layer), Some(root)) = (self.layers.get(i), &self.directory) {
                self.selected = Some(i);
                match verified_image(root, layer) {
                    Ok(im) => {
                        self.image = Some(ctx.load_texture(
                            "historical-raster",
                            im,
                            egui::TextureOptions::LINEAR,
                        ))
                    }
                    Err(e) => self.error = Some(e),
                }
                if self.modern && self.image.is_some() {
                    for j in enclosing_layers(&self.layers, i) {
                        match verified_image(root, &self.layers[j]) {
                            Ok(im) => self.underlays.push((
                                j,
                                ctx.load_texture(
                                    "regional-overview",
                                    im,
                                    egui::TextureOptions::LINEAR,
                                ),
                            )),
                            Err(e) => {
                                self.error = Some(format!("Regional overview unavailable: {e}"))
                            }
                        }
                    }
                }
            } else {
                self.error = Some("Requested raster layer unavailable".into());
            }
        }
    }
    pub(super) fn coverage_at(&self, lat: f64, lon: f64) -> bool {
        self.render_layers()
            .any(|(l, _)| layer_contains(l, lat, lon))
    }
    fn render_layers(&self) -> impl Iterator<Item = (&Layer, &egui::TextureHandle)> {
        self.underlays
            .iter()
            .filter_map(|(i, t)| self.layers.get(*i).map(|l| (l, t)))
            .chain(
                self.selected
                    .and_then(|i| self.layers.get(i))
                    .zip(self.image.as_ref()),
            )
    }
    pub(super) fn extent(&self) -> Option<(egui::Vec2, f32)> {
        let l = self.layers.get(self.selected?)?;
        self.image.as_ref()?;
        let (min_lat, max_lat) = l.corners.iter().fold((90.0_f64, -90.0_f64), |(lo, hi), p| {
            (lo.min(p.0), hi.max(p.0))
        });
        let (min_lon, max_lon) = l
            .corners
            .iter()
            .fold((180.0_f64, -180.0_f64), |(lo, hi), p| {
                (lo.min(p.1), hi.max(p.1))
            });
        let zoom = (0.8 * (360.0 / (max_lon - min_lon)).min(180.0 / (max_lat - min_lat)))
            .clamp(1.0, 1_000_000.0);
        Some((
            egui::vec2(
                ((min_lon + max_lon) / 2.0) as f32,
                ((min_lat + max_lat) / 2.0) as f32,
            ),
            zoom as f32,
        ))
    }
    pub(super) fn controls(
        &mut self,
        ui: &mut egui::Ui,
        year: &mut i32,
        _globe: bool,
    ) -> Option<(egui::Vec2, f32)> {
        let mut focus = false;
        ui.collapsing(if self.modern{"Modern regional aerial imagery"}else{"Georeferenced historical imagery"},|ui|{
            ui.small(if self.modern{"Modern reference only, independent of historical year. Offline sourced aerial imagery; not a historical event location."}else{"Offline WGS84 affine-aligned imagery; this layer is a sourced map reference, not an event location. Raster imagery is available on the map and globe."});
            if ui.button("Reload raster package").clicked(){self.reload();}
            if self.layers.is_empty(){ui.label("No raster package loaded. See DOCS.md for manifest and georeferencing requirements.");}
            let previous=self.selected;
            egui::ComboBox::from_id_salt(if self.modern{"modern_raster_layer"}else{"raster_layer"}).selected_text(self.selected.and_then(|i|self.layers.get(i)).map(|l|l.name.as_str()).unwrap_or("No image overlay")).show_ui(ui,|ui|{
                ui.selectable_value(&mut self.selected,None,"No image overlay");
                for (i,l) in self.layers.iter().enumerate(){ui.selectable_value(&mut self.selected,Some(i),&l.name);}
            });
            if previous!=self.selected{self.select(self.selected,ui.ctx());}
            if let Some(l)=self.selected.and_then(|i|self.layers.get(i)){
                let details=if self.modern{format!("{}\n{}\nSHA-256: {}",l.name,l.provenance,l.sha)}else{format!("{} | {} to {}\n{}\nSHA-256: {}",l.name,l.from,l.to,l.provenance,l.sha)};ui.add(egui::Label::new(details).wrap());
                ui.add(egui::Slider::new(&mut self.opacity,0.0..=1.0).text("Image opacity"));
                {
                if !self.modern&&!(l.from..=l.to).contains(year){ui.label("Image is outside the selected map year.");}
                if ui.add_enabled(self.image.is_some(),egui::Button::new(if self.modern{"Focus aerial image"}else{"Focus image and use its map year"})).clicked(){if !self.modern{*year=l.from;}focus=true;} }
            }
            if let Some(e)=&self.error{ui.colored_label(egui::Color32::LIGHT_RED,e);}
        });
        if focus {
            self.extent()
        } else {
            None
        }
    }
    /// Tessellate geographic coordinates onto the visible globe surface.
    /// Fully hidden triangles and partial horizon cells are omitted rather
    /// than projecting texture from the far side. Small horizon gaps are possible.
    pub(super) fn draw_globe(
        &self,
        painter: &egui::Painter,
        year: i32,
        project: &impl Fn(f64, f64) -> Option<egui::Pos2>,
    ) {
        for (layer, texture) in self.render_layers() {
            if !self.modern && !(layer.from..=layer.to).contains(&year) {
                continue;
            }
            let mesh = globe_mesh(layer, texture.id(), self.opacity, project);
            if !mesh.indices.is_empty() {
                painter.add(egui::Shape::mesh(mesh));
            }
        }
    }

    pub(super) fn draw(
        &self,
        painter: &egui::Painter,
        year: i32,
        project: &impl Fn(f64, f64) -> egui::Pos2,
    ) {
        for (layer, texture) in self.render_layers() {
            if !self.modern && !(layer.from..=layer.to).contains(&year) {
                continue;
            }
            let mut mesh = egui::Mesh::with_texture(texture.id());
            let color =
                egui::Color32::from_white_alpha((255.0 * self.opacity.clamp(0., 1.)).round() as u8);
            for ((lat, lon), uv) in layer.corners.into_iter().zip([
                egui::pos2(0., 0.),
                egui::pos2(1., 0.),
                egui::pos2(0., 1.),
                egui::pos2(1., 1.),
            ]) {
                mesh.vertices.push(egui::epaint::Vertex {
                    pos: project(lat, lon),
                    uv,
                    color,
                });
            }
            mesh.indices.extend([0, 1, 2, 2, 1, 3]);
            painter.add(egui::Shape::mesh(mesh));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn row(file: &str, sha: &str, corners: &str) -> String {
        format!("Test only\t1830\t1840\tSynthetic fixture, not historical evidence\t{file}\t{sha}\t{corners}")
    }
    #[test]
    fn enclosing_modern_layers_are_bounded_and_ordered() {
        let make = |corners: &str| {
            parse_manifest(&row("sheet.png", &"a".repeat(64), corners))
                .unwrap()
                .remove(0)
        };
        let layers = vec![
            make("7,49\t8,49\t7,48"),
            make("6,50\t9,50\t6,47"),
            make("5,51\t10,51\t5,46"),
            make("0,60\t15,60\t0,40"),
            make("20,49\t21,49\t20,48"),
        ];
        assert_eq!(enclosing_layers(&layers, 0), vec![2, 1]);
        assert!(enclosing_layers(&layers, 4).is_empty());
    }
    #[test]
    fn globe_mesh_preserves_uvs_and_omits_hidden_faces() {
        let layer = parse_manifest(&row("sheet.png", &"a".repeat(64), "7,49\t8,49\t7,48"))
            .unwrap()
            .remove(0);
        let texture = egui::TextureId::Managed(1);
        let full = globe_mesh(&layer, texture, 0.5, &|lat, lon| {
            Some(egui::pos2(lon as f32, lat as f32))
        });
        assert!(full.is_valid());
        assert_eq!(full.indices.len(), 4 * 4 * 6);
        assert_eq!(full.vertices[0].uv, egui::pos2(0., 0.));
        assert_eq!(full.vertices.last().unwrap().uv, egui::pos2(1., 1.));
        assert_eq!(full.vertices[0].color.a(), 128);
        let hidden = globe_mesh(&layer, texture, 1., &|_, _| None);
        assert!(hidden.indices.is_empty() && hidden.vertices.is_empty());
        let partial = globe_mesh(&layer, texture, 1., &|lat, lon| {
            (lon <= 7.5).then(|| egui::pos2(lon as f32, lat as f32))
        });
        assert!(partial.is_valid());
        assert_eq!(partial.indices.len(), 2 * 4 * 6);
        assert!(partial.vertices.iter().all(|v| v.uv.x <= 0.5));
    }
    #[test]
    fn manifest_rejects_invalid_geometry_dates_paths_and_hashes() {
        let sha = "a".repeat(64);
        let valid = row("sheet.png", &sha, "7,49\t8,49\t7,48");
        let layer = parse_manifest(&valid).unwrap().remove(0);
        assert_eq!(layer.corners, [(49., 7.), (49., 8.), (48., 7.), (48., 8.)]);
        for bad in [
            row("../sheet.png", &sha, "7,49\t8,49\t7,48"),
            row("C:sheet.png", &sha, "7,49\t8,49\t7,48"),
            row("sheet.png", "bad", "7,49\t8,49\t7,48"),
            row("sheet.png", &sha, "7,49\t8,49\t9,49"),
            row("sheet.png", &sha, "179,49\t-179,49\t179,48"),
            row("sheet.png", &sha, "7,NaN\t8,49\t7,48"),
            row("sheet.png", &sha, "179,89\t180,90\t179,90"),
            valid.replace("1830\t1840", "1840\t1830"),
            valid.replace("Synthetic fixture, not historical evidence", ""),
            format!("{valid}\n{valid}"),
        ] {
            assert!(parse_manifest(&bad).is_err(), "{bad}");
        }
    }
    #[test]
    fn raster_checksum_and_decode_and_mesh_are_verified() {
        struct Temp(PathBuf);
        impl Drop for Temp {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let dir = Temp(std::env::temp_dir().join(format!(
            "kf-raster-{}",
            kinforge_core::models::MediaId::new()
        )));
        std::fs::create_dir(&dir.0).unwrap();
        let file = dir.0.join("sheet.png");
        image::RgbaImage::from_pixel(32, 16, image::Rgba([70, 120, 180, 255]))
            .save(&file)
            .unwrap();
        let bytes = std::fs::read(&file).unwrap();
        let sha = format!("{:x}", Sha256::digest(&bytes));
        let layer = parse_manifest(&row("sheet.png", &sha, "7,49\t8,49\t7,48"))
            .unwrap()
            .remove(0);
        let im = verified_image(&dir.0, &layer).unwrap();
        assert_eq!(im.size, [32, 16]);
        let ctx = egui::Context::default();
        let _ = ctx.run_ui(Default::default(), |ui| {
            let tex = ctx.load_texture("test-raster", im.clone(), egui::TextureOptions::LINEAR);
            let r = Rasters {
                modern: false,
                underlays: Vec::new(),
                directory: Some(dir.0.clone()),
                layers: vec![layer.clone()],
                selected: Some(0),
                image: Some(tex),
                opacity: 0.5,
                error: None,
            };
            let project = |lat: f64, lon: f64| egui::pos2((lon * 10.) as f32, (lat * 10.) as f32);
            r.draw(ui.painter(), 1837, &project);
            r.draw(ui.painter(), 1841, &project);
            assert!(r.coverage_at(48.5, 7.5));
            assert!(!r.coverage_at(50., 7.5));
            let mut modern = r;
            modern.modern = true;
            modern.draw(ui.painter(), 1900, &project);
        });
        assert_eq!(std::fs::read(&file).unwrap(), bytes);
        std::fs::write(&file, b"changed").unwrap();
        assert!(verified_image(&dir.0, &layer)
            .unwrap_err()
            .contains("checksum"));
    }
}
