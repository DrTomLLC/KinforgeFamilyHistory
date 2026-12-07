//! Native evidence studio rendering with a read-only private input archive.
//! Only the test application's own framebuffer is captured.
use eframe::egui;
use kinforge_app::Application;
use kinforge_core::models::*;
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};
#[path = "../src/desktop_style.rs"]
mod desktop_style;
#[allow(dead_code)]
#[path = "../src/evidence_studio.rs"]
mod evidence_studio;
fn tracked_control(response: egui::Response, _key: &str) -> egui::Response {
    response
}
struct Qa {
    output: PathBuf,
    people: Vec<Person>,
    sources: Vec<Source>,
    claims: Vec<EvidenceClaim>,
    studio: evidence_studio::Studio,
    start: Instant,
    frames: u32,
    requested: bool,
    finished: bool,
}
impl eframe::App for Qa {
    fn ui(&mut self, root: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = root.ctx().clone();
        if self.finished {
            return;
        }
        self.frames += 1;
        if self.start.elapsed() > Duration::from_secs(20) {
            std::fs::write(self.output.join("result.txt"), "FAIL timeout").unwrap();
            self.finished = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        egui::CentralPanel::default().show_inside(root, |ui| {
            ui.heading("Evidence comparison");
            self.studio.show(
                ui,
                &self.claims,
                &self.people,
                &self.sources,
                None,
                "Mother",
            );
        });
        if self.frames >= 5 && !self.requested {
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
        if let Some(img) = capture {
            let [w, h] = img.size;
            let bytes: Vec<_> = img.pixels.iter().flat_map(|p| p.to_array()).collect();
            image::save_buffer(
                self.output.join("evidence.png"),
                &bytes,
                w as u32,
                h as u32,
                image::ColorType::Rgba8,
            )
            .unwrap();
            std::fs::write(
                self.output.join("result.txt"),
                format!(
                    "CAPTURED size={w}x{h} claims={} sources={} people={}\n",
                    self.claims.len(),
                    self.sources.len(),
                    self.people.len()
                ),
            )
            .unwrap();
            self.finished = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        ctx.request_repaint_after(Duration::from_millis(16));
    }
}
fn main() -> eframe::Result {
    let mut args = std::env::args_os().skip(1);
    let archive = PathBuf::from(args.next().expect("archive"));
    let output = PathBuf::from(args.next().expect("new output"));
    let width: f32 = args
        .next()
        .expect("width")
        .to_string_lossy()
        .parse()
        .unwrap();
    let height: f32 = args
        .next()
        .expect("height")
        .to_string_lossy()
        .parse()
        .unwrap();
    assert!(args.next().is_none());
    let app = Application::open_in_memory().unwrap();
    kinforge_import_export::json::import_json(
        app.database(),
        &mut std::fs::File::open(archive).unwrap(),
    )
    .unwrap();
    let claims = app.list_claims().unwrap();
    let sources = app.list_sources().unwrap();
    let people = app.list_people().unwrap();
    std::fs::create_dir(&output).unwrap();
    eframe::run_native(
        "Kinforge private evidence studio QA",
        eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default()
                .with_inner_size([width, height])
                .with_resizable(false),
            depth_buffer: 24,
            ..Default::default()
        },
        Box::new(move |cc| {
            desktop_style::apply_desktop_style(&cc.egui_ctx);
            Ok(Box::new(Qa {
                output,
                people,
                sources,
                claims,
                studio: Default::default(),
                start: Instant::now(),
                frames: 0,
                requested: false,
                finished: false,
            }))
        }),
    )
}
