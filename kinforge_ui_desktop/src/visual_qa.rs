//! Developer-only software rasterizer of Kinforge's own egui draw output.
//! No desktop capture, OS window access or live database mutation.
use super::*;
use egui::{
    epaint::{ImageData, Primitive, Vertex},
    TextureId,
};
use std::collections::HashMap;
type Textures = HashMap<TextureId, egui::ColorImage>;

fn update_textures(textures: &mut Textures, delta: egui::TexturesDelta) {
    for (id, patch) in delta.set {
        let ImageData::Color(image) = patch.image;
        if let Some([x, y]) = patch.pos {
            let dest = textures.get_mut(&id).expect("patch requires texture");
            for row in 0..image.size[1] {
                let start = (y + row) * dest.size[0] + x;
                let src = row * image.size[0];
                dest.pixels[start..start + image.size[0]]
                    .copy_from_slice(&image.pixels[src..src + image.size[0]]);
            }
        } else {
            textures.insert(id, (*image).clone());
        }
    }
}
fn cross(a: egui::Vec2, b: egui::Vec2) -> f32 {
    a.x * b.y - a.y * b.x
}
fn triangle(
    output: &mut image::RgbaImage,
    texture: &egui::ColorImage,
    clip: egui::Rect,
    a: Vertex,
    b: Vertex,
    c: Vertex,
) {
    let ab = b.pos - a.pos;
    let ac = c.pos - a.pos;
    let area = cross(ab, ac);
    if area.abs() < 0.00001 {
        return;
    }
    let x0 = a
        .pos
        .x
        .min(b.pos.x)
        .min(c.pos.x)
        .max(clip.min.x)
        .floor()
        .max(0.) as u32;
    let y0 = a
        .pos
        .y
        .min(b.pos.y)
        .min(c.pos.y)
        .max(clip.min.y)
        .floor()
        .max(0.) as u32;
    let x1 = a
        .pos
        .x
        .max(b.pos.x)
        .max(c.pos.x)
        .min(clip.max.x)
        .ceil()
        .max(0.) as u32;
    let y1 = a
        .pos
        .y
        .max(b.pos.y)
        .max(c.pos.y)
        .min(clip.max.y)
        .ceil()
        .max(0.) as u32;
    let ca = a.color.to_array();
    let cb = b.color.to_array();
    let cc = c.color.to_array();
    for y in y0..y1.min(output.height()) {
        for x in x0..x1.min(output.width()) {
            let v = egui::pos2(x as f32 + 0.5, y as f32 + 0.5) - a.pos;
            let beta = cross(v, ac) / area;
            let gamma = cross(ab, v) / area;
            let alpha = 1. - beta - gamma;
            if alpha < 0. || beta < 0. || gamma < 0. {
                continue;
            }
            let uv = a.uv.to_vec2() * alpha + b.uv.to_vec2() * beta + c.uv.to_vec2() * gamma;
            let tx = ((uv.x * texture.size[0] as f32).floor() as usize).min(texture.size[0] - 1);
            let ty = ((uv.y * texture.size[1] as f32).floor() as usize).min(texture.size[1] - 1);
            let tex = texture.pixels[ty * texture.size[0] + tx].to_array();
            let mut src = [0.; 4];
            for k in 0..4 {
                src[k] = (ca[k] as f32 * alpha + cb[k] as f32 * beta + cc[k] as f32 * gamma)
                    * tex[k] as f32
                    / 255.;
            }
            let dest = output.get_pixel_mut(x, y);
            let inverse = 1. - src[3] / 255.;
            for k in 0..3 {
                dest.0[k] = (src[k] + dest.0[k] as f32 * inverse).clamp(0., 255.) as u8;
            }
            dest.0[3] = 255;
        }
    }
}
fn capture(app: &mut KinforgeApp, tab: Tab, path: &std::path::Path) {
    rasterize(app, tab, egui::vec2(1440., 960.), Appearance::Dark)
        .save(path)
        .unwrap();
}

fn rasterize(
    app: &mut KinforgeApp,
    tab: Tab,
    size: egui::Vec2,
    appearance: Appearance,
) -> image::RgbaImage {
    let ctx = egui::Context::default();
    apply_appearance(&ctx, appearance);
    app.appearance = appearance;
    app.current_tab = tab;
    let mut textures = Textures::new();
    let mut frame = None;
    for _ in 0..4 {
        let output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                ..Default::default()
            },
            |root| app.render(root),
        );
        update_textures(&mut textures, output.textures_delta);
        frame = Some(ctx.tessellate(output.shapes, output.pixels_per_point));
    }
    let bg = ctx.global_style().visuals.panel_fill.to_array();
    let mut image = image::RgbaImage::from_pixel(size.x as u32, size.y as u32, image::Rgba(bg));
    for item in frame.unwrap() {
        let Primitive::Mesh(mesh) = item.primitive else {
            continue;
        };
        let tex = textures.get(&mesh.texture_id).expect("texture available");
        for t in mesh.indices.as_chunks::<3>().0 {
            triangle(
                &mut image,
                tex,
                item.clip_rect,
                mesh.vertices[t[0] as usize],
                mesh.vertices[t[1] as usize],
                mesh.vertices[t[2] as usize],
            );
        }
    }
    image
}
#[test]
#[ignore = "Explicit private visual QA: set KINFORGE_VISUAL_ARCHIVE and KINFORGE_VISUAL_OUTPUT"]
fn render_real_research_workspace() {
    let archive = std::env::var_os("KINFORGE_VISUAL_ARCHIVE").expect("archive path");
    let output =
        std::path::PathBuf::from(std::env::var_os("KINFORGE_VISUAL_OUTPUT").expect("output path"));
    std::fs::create_dir(&output).unwrap();
    let app = Application::open_in_memory().unwrap();
    kinforge_import_export::json::import_json(
        app.database(),
        &mut std::fs::File::open(archive).unwrap(),
    )
    .unwrap();
    let relationships = app.database().list_all_relationships().unwrap();
    let mut ui = KinforgeApp::new();
    ui.app = Some(app);
    ui.db_path_str =
        std::env::var("KINFORGE_VISUAL_LIBRARY").unwrap_or_else(|_| "Research.db".into());
    ui.refresh_people();
    ui.refresh_sources();
    ui.selected_person_id = ui
        .people
        .iter()
        .max_by_key(|p| {
            relationships
                .iter()
                .filter(|r| r.person1_id == p.id || r.person2_id == p.id)
                .count()
        })
        .map(|p| p.id.clone());
    ui.refresh_selected_person();
    capture(&mut ui, Tab::FamilyTree, &output.join("family.png"));
    capture(&mut ui, Tab::People, &output.join("profile.png"));
}

/// Synthetic software-rendering smoke test. No personal archive, GPU, screenshot
/// capture, or permanent image output is required. This is not visual approval.
#[test]
fn synthetic_workspace_rasterizes_at_minimum_and_standard_sizes() {
    let app = Application::open_in_memory().unwrap();
    let parent = app
        .add_person(Some("Synthetic"), Some("Parent"), Sex::Female, None)
        .unwrap();
    let child = app
        .add_person(Some("Synthetic"), Some("Child"), Sex::Male, None)
        .unwrap();
    let partner = app
        .add_person(Some("Synthetic"), Some("Partner"), Sex::Unknown, None)
        .unwrap();
    app.add_relationship(
        RelationshipType::ParentChild,
        parent.id.clone(),
        child.id.clone(),
        None,
    )
    .unwrap();
    app.add_relationship(
        RelationshipType::Spouse,
        parent.id.clone(),
        partner.id.clone(),
        None,
    )
    .unwrap();
    app.add_relationship(RelationshipType::ParentChild, partner.id, child.id, None)
        .unwrap();
    let mut ui = KinforgeApp::new();
    ui.app = Some(app);
    ui.db_path_str = "Synthetic visual fixture.db".into();
    ui.refresh_people();
    ui.refresh_sources();
    ui.selected_person_id = Some(parent.id.clone());
    ui.refresh_selected_person();

    for size in [egui::vec2(900., 600.), egui::vec2(1440., 960.)] {
        for appearance in [Appearance::Dark, Appearance::Light] {
            for (name, tab) in [
                ("family", Tab::FamilyTree),
                ("profile", Tab::People),
                ("transfer", Tab::People),
            ] {
                ui.selected_transfer = (name == "transfer")
                    .then(|| selected_transfer::Workspace::new(Some(&parent.id)));
                let image = rasterize(&mut ui, tab, size, appearance);
                assert_eq!(image.dimensions(), (size.x as u32, size.y as u32));
                let colors: std::collections::HashSet<_> =
                    image.pixels().step_by(13).map(|p| p.0).collect();
                assert!(
                    colors.len() >= 32,
                    "Insufficient raster detail: {name} {size:?} {appearance:?}"
                );
                println!(
                    "Synthetic {name} {size:?} {appearance:?}: {} sampled colors",
                    colors.len()
                );
            }
        }
    }
    ui.selected_transfer = None;
    assert_eq!(ui.app.as_ref().unwrap().list_people().unwrap().len(), 3);
    assert_eq!(
        ui.app
            .as_ref()
            .unwrap()
            .database()
            .list_all_relationships()
            .unwrap()
            .len(),
        3
    );
}
