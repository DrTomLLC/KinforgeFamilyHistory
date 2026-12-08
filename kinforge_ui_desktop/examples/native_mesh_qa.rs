//! Isolated native renderer qualification. Captures only this test application's
//! own framebuffer through eframe, never the OS desktop or a research database.
use eframe::{egui, glow::HasContext};
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicU8, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};
#[path = "../src/spatial_mesh.rs"]
mod spatial_mesh;
struct Qa {
    output: PathBuf,
    status: Arc<AtomicU8>,
    start: Instant,
    frames: usize,
    requested: bool,
    finished: bool,
    renderer: String,
}
impl Qa {
    fn finish(&mut self, ctx: &egui::Context, receipt: String) {
        if !self.finished {
            std::fs::write(self.output.join("result.txt"), receipt).expect("write QA receipt");
            self.finished = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}
impl eframe::App for Qa {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if self.finished {
            return;
        }
        self.frames += 1;
        let status = self.status.load(Ordering::Acquire);
        if status == 2 || self.start.elapsed() > Duration::from_secs(20) {
            self.finish(
                &ctx,
                format!(
                    "FAIL renderer={} status={status} frames={}\n",
                    self.renderer, self.frames
                ),
            );
            return;
        }
        let area = ui.max_rect();
        let painter = ui.painter_at(area);
        painter.rect_filled(area, 0., egui::Color32::from_rgb(18, 31, 43));
        let mut mesh = spatial_mesh::Mesh::default();
        // Near gold sphere submitted BEFORE far teal sphere. Correct center
        // pixel must remain gold; draw order alone would make it teal.
        mesh.sphere([0., 0., 0.85], 0.55, [0.95, 0.64, 0.14], 24);
        mesh.sphere([0., 0., -0.65], 0.78, [0.12, 0.62, 0.78], 24);
        let portrait = spatial_mesh::IdentityCard::portrait([-1.6, 0.6, 0.], 0.37);
        assert_eq!(portrait.corners().count(), 16);
        assert!(portrait
            .intersect([0., 0., 5.], [-1.6 / 5., 0.6 / 5., -1.], 0.75, 12.5)
            .is_some());
        mesh.identity_card(portrait, [0.12, 0.62, 0.78]);
        let nameplate =
            spatial_mesh::IdentityCard::nameplate([-1.6, 0.05, 0.09], 0.55, 0.16, 0.035, 0.05);
        mesh.plaque(nameplate, [0.10, 0.17, 0.23], [0.12, 0.62, 0.78]);
        mesh.sphere([1.6, -0.6, 0.], 0.37, [0.12, 0.62, 0.78], 20);
        mesh.link([-1.6, 0.6, 0.], [1.6, -0.6, 0.], 0.09, [0.67, 0.53, 0.32]);
        painter.add(spatial_mesh::callback(
            mesh,
            spatial_mesh::Camera {
                scale: area.width().min(area.height()) * 0.19,
                distance: 5.,
                pan: egui::Vec2::ZERO,
                size: area.size(),
            },
            area,
            self.status.clone(),
            ctx.clone(),
        ));
        if status == 1 && self.frames >= 4 && !self.requested {
            self.requested = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
        }
        let screenshot = ctx.input(|input| {
            input.events.iter().find_map(|event| {
                if let egui::Event::Screenshot { image, .. } = event {
                    Some(image.clone())
                } else {
                    None
                }
            })
        });
        if let Some(img) = screenshot {
            let [w, h] = img.size;
            let center = img.pixels[(h / 2) * w + w / 2];
            let [r, g, b, _] = center.to_array();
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
            let passed =
                status == 1 && r > b.saturating_add(70) && g > 70 && teal > 200 && gold > 200;
            let bytes: Vec<_> = img.pixels.iter().flat_map(|p| p.to_array()).collect();
            image::save_buffer(
                self.output.join("frame.png"),
                &bytes,
                w as u32,
                h as u32,
                image::ColorType::Rgba8,
            )
            .unwrap();
            self.finish(&ctx,format!("{} renderer={} size={w}x{h} center={r},{g},{b} teal_pixels={teal} gold_pixels={gold} frames={}\n",if passed{"PASS"}else{"FAIL"},self.renderer,self.frames));
            return;
        }
        ctx.request_repaint_after(Duration::from_millis(16));
    }
    fn on_exit(&mut self, gl: Option<&eframe::glow::Context>) {
        if let Some(gl) = gl {
            spatial_mesh::release(gl);
        }
    }
}
fn main() -> eframe::Result {
    let output = PathBuf::from(std::env::args_os().nth(1).expect("new output directory"));
    std::fs::create_dir(&output).expect("fresh QA output directory");
    eframe::run_native(
        "Kinforge isolated GPU qualification",
        eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default()
                .with_inner_size([800., 600.])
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
            Ok(Box::new(Qa {
                output,
                status: Arc::new(AtomicU8::new(0)),
                start: Instant::now(),
                frames: 0,
                requested: false,
                finished: false,
                renderer,
            }))
        }),
    )
}
