//! Native rendering of an explicitly supplied, checksum-verified historical raster package.
use eframe::egui;
use kinforge_core::models::*;
#[path = "../src/geographic_globe.rs"]
mod geographic_globe;
#[allow(dead_code)]
#[path = "../src/historical_jurisdiction.rs"]
mod historical_jurisdiction;
#[allow(dead_code)]
#[path = "../src/spatial_mesh.rs"]
mod spatial_mesh;
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};
#[path = "../src/desktop_style.rs"]
mod desktop_style;
#[allow(dead_code)]
#[path = "../src/historical_raster.rs"]
mod historical_raster;
struct Qa {
    rasters: historical_raster::Rasters,
    year: i32,
    globe: Option<geographic_globe::Globe>,
    jurisdictions: historical_jurisdiction::References,
    place: Place,
    selected: Option<PlaceId>,
    output: PathBuf,
    started: Instant,
    frames: u32,
    requested: bool,
    finished: bool,
}
impl eframe::App for Qa {
    fn ui(&mut self, root: &mut egui::Ui, _: &mut eframe::Frame) {
        let ctx = root.ctx().clone();
        if self.finished {
            return;
        }
        if self.started.elapsed() > Duration::from_secs(30) {
            std::fs::write(self.output.join("result.txt"), "FAIL timeout").unwrap();
            self.finished = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        self.frames += 1;
        egui::CentralPanel::default().show_inside(root, |ui| {
            ui.heading("Historical raster qualification");
            ui.label(format!(
                "Map year: {} | offline, checksum-verified source",
                self.year
            ));
            let _ = self
                .rasters
                .controls(ui, &mut self.year, self.globe.is_some());
            self.jurisdictions.controls(ui);
            if let Some(globe) = &mut self.globe {
                let locations = [(&self.place, 40.8068, -74.1854)];
                let counts = std::collections::HashMap::new();
                let lines = Vec::new();
                globe.show(
                    ui,
                    geographic_globe::Scene {
                        locations: &locations,
                        counts: &counts,
                        labels: true,
                        coast: &lines,
                        borders: None,
                        historical: &lines,
                        rasters: &self.rasters,
                        modern_rasters: None,
                        historical_year: self.year,
                        connections: &[],
                    },
                    &mut self.selected,
                );
                self.jurisdictions.show(ui, &self.place, self.year);
                return;
            }
            let Some((center, zoom)) = self.rasters.extent() else {
                ui.label("No verified image");
                return;
            };
            let (rect, _) = ui.allocate_exact_size(
                egui::vec2(
                    ui.available_width().max(240.),
                    ui.available_height().max(240.),
                ),
                egui::Sense::hover(),
            );
            let painter = ui.painter_at(rect);
            painter.rect_filled(rect, 0., ui.visuals().faint_bg_color);
            let project = |lat: f64, lon: f64| {
                egui::pos2(
                    rect.center().x + (lon as f32 - center.x) / 360. * rect.width() * zoom,
                    rect.center().y - (lat as f32 - center.y) / 180. * rect.height() * zoom,
                )
            };
            self.rasters.draw(&painter, self.year, &project);
        });
        if self.frames >= 6 && !self.requested {
            self.requested = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
        }
        let capture = ctx.input(|i| {
            i.events.iter().find_map(|e| {
                if let egui::Event::Screenshot { image, .. } = e {
                    Some(image.clone())
                } else {
                    None
                }
            })
        });
        if let Some(im) = capture {
            assert!(
                self.rasters.extent().is_some(),
                "verified image must be loaded"
            );
            let [w, h] = im.size;
            let bytes: Vec<_> = im.pixels.iter().flat_map(|p| p.to_array()).collect();
            image::save_buffer(
                self.output.join("raster.png"),
                &bytes,
                w as u32,
                h as u32,
                image::ColorType::Rgba8,
            )
            .unwrap();
            std::fs::write(
                self.output.join("result.txt"),
                format!("CAPTURED raster {w}x{h} year={}\n", self.year),
            )
            .unwrap();
            self.finished = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        ctx.request_repaint_after(Duration::from_millis(16));
    }
}
fn main() -> eframe::Result<()> {
    let mut args = std::env::args_os().skip(1);
    let reference = PathBuf::from(args.next().expect("reference path"));
    let output = PathBuf::from(args.next().expect("new output path"));
    let year = args
        .next()
        .expect("year")
        .to_string_lossy()
        .parse::<i32>()
        .unwrap();
    let width = args
        .next()
        .expect("width")
        .to_string_lossy()
        .parse::<f32>()
        .unwrap();
    let height = args
        .next()
        .expect("height")
        .to_string_lossy()
        .parse::<f32>()
        .unwrap();
    let mode = args
        .next()
        .map(|v| v.to_string_lossy().into_owned())
        .unwrap_or_else(|| "flat".into());
    assert!(matches!(mode.as_str(), "flat" | "globe" | "back") && args.next().is_none());
    std::fs::create_dir(&output).unwrap();
    eframe::run_native(
        "Kinforge historical raster QA",
        eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default()
                .with_inner_size([width, height])
                .with_resizable(false),
            ..Default::default()
        },
        Box::new(move |cc| {
            desktop_style::apply_desktop_style(&cc.egui_ctx);
            let mut rasters = historical_raster::Rasters::default();
            rasters.configure(&reference);
            rasters.select(Some(0), &cc.egui_ctx);
            assert!(rasters.extent().is_some(), "verified image must be loaded");
            let mut jurisdictions = historical_jurisdiction::References::default();
            jurisdictions.configure(&reference);
            let mut place = Place::new("Bloomfield, Essex County, New Jersey");
            place.id = PlaceId::from_str("53b1ad58-73db-4d89-9f61-586c37cf801a").unwrap();
            let selected = Some(place.id.clone());
            let globe = if mode == "flat" {
                None
            } else {
                let mut g = geographic_globe::Globe::default();
                let (center, _zoom) = rasters.extent().unwrap();
                if mode == "globe" {
                    g.focus(center.y as f64, center.x as f64);
                } else {
                    g.focus(
                        -(center.y as f64),
                        (center.x as f64 + 360.).rem_euclid(360.) - 180.,
                    );
                }
                Some(g)
            };
            Ok(Box::new(Qa {
                globe,
                jurisdictions,
                place,
                selected,
                rasters,
                year,
                output,
                started: Instant::now(),
                frames: 0,
                requested: false,
                finished: false,
            }))
        }),
    )
}
