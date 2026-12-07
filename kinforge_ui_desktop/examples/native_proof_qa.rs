//! Native proof workspace rendering with a read-only private input archive.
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
#[path = "../src/proof_workspace.rs"]
mod proof_workspace;
struct Qa {
    output: PathBuf,
    app: Application,
    studio: proof_workspace::Workspace,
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
            ui.heading("Research case qualification");
            ui.label("Isolated in-memory copy; no changes to the source archive.");
        });
        self.studio.show(&ctx, Some(&self.app));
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
                self.output.join("proof.png"),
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
                    self.app.list_claims().unwrap().len(),
                    self.app.list_sources().unwrap().len(),
                    self.app.list_people().unwrap().len()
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
    let first = claims
        .iter()
        .find(|a| {
            claims.iter().any(|b| {
                a.person_id == b.person_id
                    && question_key(&a.field) == question_key(&b.field)
                    && a.proposed_value != b.proposed_value
            })
        })
        .expect("competing assertions");
    let mut studio = proof_workspace::Workspace::default();
    studio.open();
    studio.for_question(&app, first.person_id.clone(), first.field.clone());
    std::fs::create_dir(&output).unwrap();
    eframe::run_native(
        "Kinforge private proof workspace QA",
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
                app,
                studio,
                start: Instant::now(),
                frames: 0,
                requested: false,
                finished: false,
            }))
        }),
    )
}
