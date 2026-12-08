//! Explicit private QA of the real family-tree workspace using a read-only
//! exported archive imported into memory. Captures only its own framebuffer.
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
#[path = "../src/family_tree.rs"]
mod family_tree;
#[allow(dead_code)]
#[path = "../src/print_report.rs"]
mod print_report;
// This family-only executable does not include the globe; its shared renderer
// retains the sphere implementation for globe rendering and mesh unit tests.
#[allow(dead_code)]
#[path = "../src/spatial_mesh.rs"]
mod spatial_mesh;
fn tracked_control(response: egui::Response, _key: &str) -> egui::Response {
    response
}
fn tracked_action(ui: &mut egui::Ui, label: &str) -> egui::Response {
    ui.button(label)
}

struct Qa {
    app: Application,
    output: PathBuf,
    people: Vec<Person>,
    relationships: Vec<Relationship>,
    events: Vec<Event>,
    focal: PersonId,
    tree: family_tree::Tree,
    started: Instant,
    last: Instant,
    times: Vec<f64>,
    requested: bool,
    finished: bool,
    renderer: String,
}
impl Qa {
    fn finish(&mut self, ctx: &egui::Context, receipt: String) {
        if !self.finished {
            std::fs::write(self.output.join("result.txt"), receipt).expect("write receipt");
            self.finished = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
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
        if self.started.elapsed() > Duration::from_secs(30) {
            self.finish(&ctx, "FAIL timeout\n".into());
            return;
        }
        egui::CentralPanel::default().show_inside(root, |ui| {
            match self.tree.show(
                ui,
                &self.people,
                &self.relationships,
                &self.events,
                &self.focal,
                Some(&self.app),
            ) {
                Some(family_tree::Action::Focus(id) | family_tree::Action::Profile(id)) => {
                    self.focal = id
                }
                None => {}
            }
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
            let teal = img
                .pixels
                .iter()
                .filter(|p| p.b() > p.r().saturating_add(45) && p.g() > 90)
                .count();
            let gold = img
                .pixels
                .iter()
                .filter(|p| p.r() > p.b().saturating_add(70) && p.g() > 70)
                .count();
            let bytes: Vec<_> = img.pixels.iter().flat_map(|p| p.to_array()).collect();
            image::save_buffer(
                self.output.join("family.png"),
                &bytes,
                w as u32,
                h as u32,
                image::ColorType::Rgba8,
            )
            .unwrap();
            let mut samples = self.times[5..].to_vec();
            samples.sort_by(f64::total_cmp);
            let p95 = samples[((samples.len() - 1) as f64 * 0.95).ceil() as usize];
            let passed = teal > 500 && gold > 100 && w > 0 && h > 0;
            self.finish(&ctx,format!("{} renderer={} size={w}x{h} library_people={} library_relationships={} teal_pixels={teal} gold_pixels={gold} warm_frame_intervals={} p95_ms={p95:.2}\n",if passed{"PASS"}else{"FAIL"},self.renderer,self.people.len(),self.relationships.len(),samples.len()));
            return;
        }
        // Continuous redraw for a bounded warm-frame interval sample.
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
    let output = PathBuf::from(args.next().expect("new output directory"));
    let width: f32 = args
        .next()
        .expect("width")
        .to_string_lossy()
        .parse()
        .expect("width");
    let height: f32 = args
        .next()
        .expect("height")
        .to_string_lossy()
        .parse()
        .expect("height");
    assert!(width >= 900. && height >= 600. && width <= 1920. && height <= 1200.);
    assert!(args.next().is_none());
    let app = Application::open_in_memory().unwrap();
    kinforge_import_export::json::import_json(
        app.database(),
        &mut std::fs::File::open(archive).unwrap(),
    )
    .unwrap();
    let people = app.list_people().unwrap();
    let relationships = app.database().list_all_relationships().unwrap();
    let events = app.database().list_all_events().unwrap();
    let focal = people
        .iter()
        .max_by_key(|p| {
            relationships
                .iter()
                .filter(|r| r.person1_id == p.id || r.person2_id == p.id)
                .count()
        })
        .expect("person")
        .id
        .clone();
    std::fs::create_dir(&output).expect("fresh output");
    let mut tree = family_tree::Tree::default();
    tree.invalidate_portraits();
    tree.open_spatial();
    eframe::run_native(
        "Kinforge private family scene QA",
        eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default()
                .with_inner_size([width, height])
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
            assert!(spatial_mesh::native_available(&cc.egui_ctx));
            desktop_style::apply_desktop_style(&cc.egui_ctx);
            Ok(Box::new(Qa {
                app,
                output,
                people,
                relationships,
                events,
                focal,
                tree,
                started: Instant::now(),
                last: Instant::now(),
                times: Vec::new(),
                requested: false,
                finished: false,
                renderer,
            }))
        }),
    )
}
