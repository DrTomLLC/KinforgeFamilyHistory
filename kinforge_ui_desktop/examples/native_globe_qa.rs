//! Isolated actual research globe QA: read-only input archive, in-memory DB,
//! explicit reference file, and application-owned framebuffer capture.
use eframe::{egui, glow::HasContext};
use kinforge_app::Application;
use kinforge_core::models::*;
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};
#[path = "../src/desktop_style.rs"]
mod desktop_style;
#[path = "../src/event_order.rs"]
mod event_order;
#[path = "../src/geographic_globe.rs"]
mod geographic_globe;
#[allow(dead_code)]
#[path = "../src/geography.rs"]
mod geography;
#[path = "../src/historical_jurisdiction.rs"]
mod historical_jurisdiction;
#[path = "../src/historical_raster.rs"]
mod historical_raster;
#[allow(dead_code)]
#[path = "../src/spatial_mesh.rs"]
mod spatial_mesh;

fn tracked_control(response: egui::Response, _key: &str) -> egui::Response {
    response
}

struct Qa {
    app: Application,
    view: geography::Geography,
    output: PathBuf,
    start: Instant,
    last: Instant,
    times: Vec<f64>,
    requested: bool,
    finished: bool,
    renderer: String,
}
impl Qa {
    fn finish(&mut self, ctx: &egui::Context, result: String) {
        self.finished = true;
        std::fs::write(self.output.join("result.txt"), result).unwrap();
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }
}
impl eframe::App for Qa {
    fn ui(&mut self, root: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = root.ctx().clone();
        if self.finished {
            return;
        }
        let now = Instant::now();
        self.times.push((now - self.last).as_secs_f64() * 1000.);
        self.last = now;
        if self.start.elapsed() > Duration::from_secs(30) {
            self.finish(&ctx, "FAIL timeout\n".into());
            return;
        }
        egui::CentralPanel::default().show_inside(root, |ui| {
            self.view.show(ui, &self.app, None);
        });
        if self.times.len() >= 65 && !self.requested {
            self.requested = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
        }
        let screenshot = ctx.input(|i| {
            i.events.iter().find_map(|e| {
                if let egui::Event::Screenshot { image, .. } = e {
                    Some(image.clone())
                } else {
                    None
                }
            })
        });
        if let Some(img) = screenshot {
            let [w, h] = img.size;
            let ocean = img
                .pixels
                .iter()
                .filter(|p| p.b() > p.r().saturating_add(35) && p.g() > 35 && p.b() > 60)
                .count();
            let markers = img
                .pixels
                .iter()
                .filter(|p| p.g() > 200 && p.b() > 180 && p.r() < 150)
                .count();
            let bytes: Vec<_> = img.pixels.iter().flat_map(|p| p.to_array()).collect();
            image::save_buffer(
                self.output.join("globe.png"),
                &bytes,
                w as u32,
                h as u32,
                image::ColorType::Rgba8,
            )
            .unwrap();
            let mut samples = self.times[5..].to_vec();
            samples.sort_by(f64::total_cmp);
            let p95 = samples[((samples.len() - 1) as f64 * 0.95).ceil() as usize];
            self.finish(&ctx,format!("{} renderer={} size={w}x{h} ocean_pixels={ocean} marker_pixels={markers} samples={} p95_ms={p95:.2}\n",if ocean>5000&&markers>10{"PASS"}else{"FAIL"},self.renderer,samples.len()));
            return;
        }
        ctx.request_repaint();
    }
    fn on_exit(&mut self, gl: Option<&eframe::glow::Context>) {
        if let Some(gl) = gl {
            spatial_mesh::release(gl);
        }
    }
}
fn main() -> eframe::Result {
    let mut args = std::env::args_os().skip(1);
    let archive = PathBuf::from(args.next().expect("archive"));
    let references = PathBuf::from(args.next().expect("references"));
    let output = PathBuf::from(args.next().expect("new output"));
    assert!(args.next().is_none());
    assert!(archive.is_file() && references.is_file());
    let app = Application::open_in_memory().unwrap();
    kinforge_import_export::json::import_json(
        app.database(),
        &mut std::fs::File::open(archive).unwrap(),
    )
    .unwrap();
    let mut view = geography::Geography::default();
    view.configure_references(references);
    view.open_globe();
    std::fs::create_dir(&output).expect("fresh output directory");
    eframe::run_native(
        "Kinforge private globe QA",
        eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default()
                .with_inner_size([1440., 960.])
                .with_resizable(false),
            depth_buffer: 24,
            ..Default::default()
        },
        Box::new(move |cc| {
            let renderer = cc
                .gl
                .as_ref()
                .map(|gl| unsafe { gl.get_parameter_string(eframe::glow::RENDERER) })
                .unwrap_or_else(|| "No OpenGL context".into());
            cc.egui_ctx
                .data_mut(|d| d.insert_temp(egui::Id::new("kinforge-native-gl"), cc.gl.is_some()));
            desktop_style::apply_desktop_style(&cc.egui_ctx);
            Ok(Box::new(Qa {
                app,
                view,
                output,
                start: Instant::now(),
                last: Instant::now(),
                times: Vec::new(),
                requested: false,
                finished: false,
                renderer,
            }))
        }),
    )
}
