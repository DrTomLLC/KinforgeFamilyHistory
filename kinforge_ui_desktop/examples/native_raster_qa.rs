//! Native rendering of an explicitly supplied, checksum-verified historical raster package.
use eframe::egui;
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};
#[path = "../src/desktop_style.rs"]
mod desktop_style;
#[path = "../src/historical_raster.rs"]
mod historical_raster;
struct Qa {
    rasters: historical_raster::Rasters,
    year: i32,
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
            let _ = self.rasters.controls(ui, &mut self.year, false);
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
    assert!(args.next().is_none());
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
            Ok(Box::new(Qa {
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
