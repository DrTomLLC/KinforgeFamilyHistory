//! Opt-in developer build only. Runs the complete application renderer with
//! a private archive imported into memory. Never opens a production database.
use super::*;
use std::time::{Duration, Instant};
const VIEWS: &[(&str, Tab)] = &[
    ("profile", Tab::People),
    ("profile-timeline", Tab::People),
    ("profile-family", Tab::People),
    ("family", Tab::FamilyTree),
    ("spatial", Tab::FamilyTree),
    ("immersive-tree", Tab::FamilyTree),
    ("tree-path", Tab::FamilyTree),
    ("tree-export", Tab::FamilyTree),
    ("tree-camera", Tab::FamilyTree),
    ("immersive-globe", Tab::Geography),
    ("globe", Tab::Geography),
    ("geo-controls", Tab::Geography),
    ("geo-evidence", Tab::Geography),
    ("map", Tab::Geography),
    ("globe-local", Tab::Geography),
    ("globe-flight", Tab::Geography),
    ("map-local", Tab::Geography),
    ("map-deep", Tab::Geography),
    ("places", Tab::Places),
    ("research", Tab::Research),
    ("evidence", Tab::Evidence),
    ("sources", Tab::Sources),
    ("documents", Tab::Media),
    ("document-reading", Tab::Media),
    ("document-research", Tab::Media),
    ("compare-split", Tab::Media),
    ("compare-full", Tab::Media),
    ("original-detail", Tab::Media),
    ("tasks", Tab::Tasks),
    ("reports", Tab::Reports),
    ("exchange", Tab::ImportExport),
    ("settings", Tab::Settings),
];
const TREE_VIEWS: &[(&str, Tab)] = &[
    ("family", Tab::FamilyTree),
    ("spatial", Tab::FamilyTree),
    ("extended-chart", Tab::FamilyTree),
    ("extended-spatial", Tab::FamilyTree),
    ("ancestors-chart", Tab::FamilyTree),
    ("descendants-chart", Tab::FamilyTree),
    ("immersive-tree", Tab::FamilyTree),
];
const FOUNDATION_VIEWS: &[(&str, Tab)] = &[
    ("profile", Tab::People),
    ("profile-family", Tab::People),
    ("research", Tab::Research),
    ("library-search", Tab::Research),
    ("settings", Tab::Settings),
    ("settings-large", Tab::Settings),
    ("relationship-dialog", Tab::People),
    ("event-editor", Tab::People),
];
const RELATIONSHIP_VIEWS: &[(&str, Tab)] = &[
    ("profile-family", Tab::People),
    ("relationship-edit", Tab::People),
    ("relationship-removal", Tab::People),
];
const LOCALITY_VIEWS: &[(&str, Tab)] = &[
    ("locality-search", Tab::Places),
    ("locality-inspector", Tab::Places),
    ("locality-evidence", Tab::Geography),
    ("locality-map", Tab::Geography),
];
struct Capture {
    views: &'static [(&'static str, Tab)],
    app: KinforgeApp,
    output: PathBuf,
    index: usize,
    frames: u32,
    pending: bool,
    start: Instant,
    finished: bool,
    results: String,
}
impl Capture {
    fn select(&mut self) {
        let (name, tab) = self.views[self.index];
        self.app.current_tab = tab;
        self.app.show_add_relationship = name == "relationship-dialog";
        self.app.show_add_person = name == "relative-entry";
        if self.app.show_add_person {
            self.app.person_form = PersonForm {
                relative_to: self.app.selected_person_id.clone(),
                relative_kind: Some(RelativeKind::Child),
                given: "Synthetic".into(),
                surname: "Relative".into(),
                sex: "Unknown".into(),
                relationship_notes: "Reviewed documentary relationship. ".repeat(40),
                ..Default::default()
            };
        }
        self.app.edit_event = None;
        self.app.edit_relationship = None;
        self.app.delete_relationship = None;
        if matches!(name, "relationship-edit" | "relationship-removal") {
            let rel = self
                .app
                .person_relationships
                .first()
                .cloned()
                .expect("Recorded QA relationship");
            if name == "relationship-edit" {
                self.app.edit_relationship = Some((rel.clone(), rel));
            } else {
                self.app.delete_relationship = Some(rel);
            }
        }
        if self.app.show_add_relationship {
            let owner = self
                .app
                .selected_person_id
                .clone()
                .expect("Selected QA person");
            let candidate = self
                .app
                .people
                .iter()
                .find(|p| p.id != owner)
                .expect("Other QA person");
            self.app.relationship_owner = Some(owner);
            self.app.rel_person2_id_str = candidate.id.as_str();
            self.app.rel_type_str = "ParentChild".into();
            self.app.rel_reverse = true;
        }
        if name == "event-editor" {
            let event = self
                .app
                .person_events
                .first()
                .cloned()
                .expect("Recorded QA event");
            self.app.edit_event = Some(EventEdit::new(event));
        }
        self.app.show_problems = name == "family-problems";
        if self.app.show_problems {
            if let Some(app) = self.app.app.as_ref() {
                self.app.problems.refresh(app);
            }
        }
        self.app.show_fulltext = name == "library-search";
        if self.app.show_fulltext {
            if let Some(app) = self.app.app.as_ref() {
                let term = self
                    .app
                    .people
                    .iter()
                    .flat_map(|p| p.names.iter())
                    .filter_map(|n| n.surname.as_deref())
                    .find(|s| s.chars().all(|c| c.is_alphabetic()) && !s.is_empty())
                    .expect("Recorded searchable surname required");
                self.app.fulltext.query = format!("\"{term}\"");
                self.app.fulltext.run(app, 0);
                assert!(self.app.fulltext.page.as_ref().is_some_and(|p| p.total > 0));
            }
        }
        self.app.profile_jump = match name {
            "profile-timeline" => Some("timeline"),
            "profile-family" => Some("family"),
            _ => None,
        };
        self.app.immersive_workspace = name.starts_with("immersive-");
        self.app
            .geography
            .qa_panels(name == "geo-controls", name == "geo-evidence");
        self.app.family_tree.qa_panels(
            name == "tree-path",
            name == "tree-export",
            false,
            name == "tree-camera",
        );
        self.app.media_library.qa_close_preview();
        if matches!(name, "compare-split" | "compare-full") {
            if let Some(app) = self.app.app.as_ref() {
                self.app
                    .media_library
                    .qa_compare(app, name == "compare-full");
            }
        }
        if matches!(name, "document-reading" | "document-research") {
            if let Some(app) = self.app.app.as_ref() {
                self.app
                    .media_library
                    .qa_preview(app, name == "document-reading");
            }
        }
        self.app.family_tree.direction = match name {
            "extended-chart" | "extended-spatial" => family_tree::Direction::Extended,
            "ancestors-chart" => family_tree::Direction::Ancestors,
            "descendants-chart" => family_tree::Direction::Descendants,
            _ => family_tree::Direction::Family,
        };
        match name {
            "family" | "extended-chart" | "ancestors-chart" | "descendants-chart" => {
                self.app.family_tree.open_chart()
            }
            "spatial" | "extended-spatial" | "immersive-tree" | "tree-path" | "tree-export"
            | "tree-camera" => self.app.family_tree.open_spatial(),
            "globe" | "immersive-globe" | "geo-controls" | "geo-evidence" => {
                self.app.geography.open_globe()
            }
            "map" => self.app.geography.open_map(),
            "globe-local" => self.app.geography.qa_local(true, 40.8098, -74.1869, 32768.),
            "globe-flight" => self.app.geography.qa_flight(),
            "map-local" => self
                .app
                .geography
                .qa_local(false, 40.8098, -74.1869, 20000.),
            "map-deep" => self
                .app
                .geography
                .qa_local(false, 40.8098, -74.1869, 200_000.),
            _ => {}
        }
        if matches!(
            name,
            "locality-search" | "locality-inspector" | "locality-evidence" | "locality-map"
        ) {
            let (place, alias, date, coordinate) = {
                let app = self.app.app.as_ref().expect("Isolated QA library");
                let records = app.database().list_locality_assertions().unwrap();
                let (alias, text, date) = records.iter().find_map(|record| {
                    match (&record.value, record.from, record.to) {
                        (LocalityValue::Name { text, .. }, Some(from), Some(_))
                            if records.iter().any(|r| r.place_id == record.place_id
                                && matches!(&r.value, LocalityValue::Coordinates { .. })) =>
                        {
                            Some((record, text.clone(), from))
                        }
                        _ => None,
                    }
                }).expect("QA archive must contain a bounded alias and coordinate assertion at the same place");
                let place = app.get_place(&alias.place_id).unwrap();
                let coordinate = records
                    .into_iter()
                    .find(|r| {
                        r.place_id == place.id
                            && matches!(&r.value, LocalityValue::Coordinates { .. })
                    })
                    .expect("QA coordinate assertion");
                (place, text, date, coordinate)
            };
            self.app.place_usage = None;
            self.app.place_filter = format!("alias: {alias} @ {date}");
            self.app.place_name_only = false;
            if name == "locality-inspector" {
                self.app.inspect_place(&place.id);
                assert!(self.app.place_usage.is_some());
            }
            if name == "locality-evidence" {
                self.app.geography.focus_location(&place);
                self.app.geography.open_map();
                self.app.geography.qa_panels(false, true);
            }
            if name == "locality-map" {
                self.app.geography.qa_assertion_preview(&place, coordinate);
            }
        }
        self.frames = 0;
        self.pending = false;
    }
}
impl eframe::App for Capture {
    fn ui(&mut self, root: &mut egui::Ui, _: &mut eframe::Frame) {
        let ctx = root.ctx().clone();
        if self.finished {
            return;
        }
        if self.start.elapsed() > Duration::from_secs(90) {
            std::fs::write(
                self.output.join("result.txt"),
                format!(
                    "FAIL timeout at {}\n{}",
                    self.views[self.index].0, self.results
                ),
            )
            .unwrap();
            self.finished = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        if self.frames == 0 && self.views[self.index].0 == "original-detail" {
            if let Some(app) = self.app.app.as_ref() {
                self.app.media_library.qa_detail(app, &ctx);
            }
            assert!(
                self.app.media_library.qa_detail_ready(),
                "Actual census original-pixel view unavailable"
            );
        }
        if self.frames == 0 {
            self.app.interface_scale = if self.views[self.index].0 == "settings-large" {
                InterfaceScale::Large
            } else {
                InterfaceScale::Standard
            };
            self.app.interface_scale.apply(&ctx);
        }
        self.app.render(root);
        self.frames += 1;
        let ready =
            self.views[self.index].0 != "globe-flight" || self.app.geography.qa_flight_arrived();
        if ready && self.frames >= 8 && !self.pending {
            self.pending = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
        }
        let captured = ctx.input(|i| {
            i.events.iter().find_map(|e| {
                if let egui::Event::Screenshot { image, .. } = e {
                    Some(image.clone())
                } else {
                    None
                }
            })
        });
        if let Some(image) = captured {
            let [w, h] = image.size;
            let bytes: Vec<_> = image.pixels.iter().flat_map(|p| p.to_array()).collect();
            let name = self.views[self.index].0;
            image::save_buffer(
                self.output.join(format!("{name}.png")),
                &bytes,
                w as u32,
                h as u32,
                image::ColorType::Rgba8,
            )
            .unwrap();
            self.results.push_str(&format!("CAPTURED {name} {w}x{h}\n"));
            self.index += 1;
            if self.index == self.views.len() {
                std::fs::write(
                    self.output.join("result.txt"),
                    format!(
                        "PASS {} complete application views\n{}",
                        self.views.len(),
                        self.results
                    ),
                )
                .unwrap();
                self.finished = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                return;
            }
            self.select();
        }
        ctx.request_repaint_after(Duration::from_millis(16));
    }
    fn on_exit(&mut self, gl: Option<&eframe::glow::Context>) {
        if let Some(gl) = gl {
            spatial_mesh::release(gl);
        }
    }
}
pub(super) fn run() -> eframe::Result {
    let mut args = std::env::args_os().skip(2);
    let archive = PathBuf::from(args.next().expect("private JSON archive"));
    let reference = PathBuf::from(args.next().expect("isolated reference file"));
    let output = PathBuf::from(args.next().expect("new output directory"));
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
    let appearance = args
        .next()
        .map(|arg| Appearance::parse(&arg.to_string_lossy()).expect("Dark or Light"))
        .unwrap_or_default();
    let views = match args.next().as_deref().and_then(|s| s.to_str()) {
        None => VIEWS,
        Some("tree") => TREE_VIEWS,
        Some("foundation") => FOUNDATION_VIEWS,
        Some("relationships") => RELATIONSHIP_VIEWS,
        Some("exchange") => &[("exchange", Tab::ImportExport)],
        Some("problems") => &[("family-problems", Tab::Research)],
        Some("groups") => &[("person-groups", Tab::People)],
        Some("bookmarks") => &[("person-bookmarks", Tab::People)],
        Some("libraries") => &[("library-switch", Tab::People)],
        Some("relative") => &[("relative-entry", Tab::People)],
        Some("localities") => LOCALITY_VIEWS,
        _ => panic!(
            "Expected optional tree, foundation, relationships, exchange, problems, groups, bookmarks, libraries, relative or localities QA scope"
        ),
    };
    assert!(
        args.next().is_none()
            && width.is_finite()
            && height.is_finite()
            && (900. ..=1920.).contains(&width)
            && (600. ..=1200.).contains(&height)
    );
    assert_eq!(archive.extension().and_then(|x| x.to_str()), Some("json"));
    assert_eq!(
        reference.file_name().and_then(|x| x.to_str()),
        Some("location-references.tsv")
    );
    assert!(archive.is_file() && reference.is_file());
    std::fs::create_dir(&output).unwrap();
    let mut db = Application::open_in_memory().unwrap();
    db.config.backup_on_open = false;
    db.config.backup_on_close = false;
    db.config.automatic_backup_minutes = 0;
    db.config.secondary_backup_dir = None;
    db.config.database_path = output.join("Private-QA.db");
    kinforge_import_export::json::import_json(
        db.database(),
        &mut std::fs::File::open(archive).unwrap(),
    )
    .unwrap();
    let relations = db.database().list_all_relationships().unwrap();
    let mut app = KinforgeApp::new();
    app.appearance = appearance;
    app.app = Some(db);
    app.db_path_str = reference
        .with_file_name("Private-QA.db")
        .to_string_lossy()
        .into_owned();
    app.refresh_people();
    app.refresh_sources();
    assert!(!app.people.is_empty());
    app.selected_person_id = app
        .people
        .iter()
        .max_by_key(|p| {
            relations
                .iter()
                .filter(|r| r.person1_id == p.id || r.person2_id == p.id)
                .count()
        })
        .map(|p| p.id.clone());
    app.refresh_selected_person();
    if views.iter().any(|(name, _)| *name == "person-groups") {
        let db = app.app.as_ref().unwrap();
        let group = db.create_person_group("Bookmarks — QA").unwrap();
        let owner = app.selected_person_id.as_ref().unwrap();
        db.set_person_group_member(&group.id, owner, true).unwrap();
        if let Some(other) = app.people.iter().find(|p| &p.id != owner) {
            db.set_person_group_member(&group.id, &other.id, true)
                .unwrap();
        }
        db.create_person_group("Research review — QA").unwrap();
        app.person_groups.refresh(db);
        app.person_groups.select_for_qa(group.id);
    }
    if views.iter().any(|(name, _)| *name == "person-bookmarks") {
        let db = app.app.as_ref().unwrap();
        let owner = app.selected_person_id.as_ref().unwrap();
        db.set_person_bookmark(owner, true).unwrap();
        if let Some(other) = app.people.iter().find(|p| &p.id != owner) {
            db.set_person_bookmark(&other.id, true).unwrap();
        }
        app.person_groups.refresh(db);
        app.person_groups.select_bookmarks_for_qa();
    }
    if views.iter().any(|(name, _)| *name == "library-switch") {
        app.db_path_str = "Research library.db".into();
        app.library_dialog = true;
        // Display synthetic preferences, never read or write owner history.
        app.recent_history_path = Some(PathBuf::from("C:\\Research\\QA-only-recent.json"));
        app.remember_recent_libraries = true;
        app.library_target = "C:\\Research\\Second library.db".into();
        app.recent_libraries = vec![PathBuf::from("C:\\Research\\Earlier library.db")];
    }
    app.selected_source = app.sources.first().map(|s| s.id.clone());
    eframe::run_native(
        "Kinforge private workspace QA",
        eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default()
                .with_inner_size([width, height])
                .with_resizable(false),
            renderer: eframe::Renderer::Glow,
            depth_buffer: 24,
            ..Default::default()
        },
        Box::new(move |cc| {
            apply_appearance(&cc.egui_ctx, appearance);
            cc.egui_ctx
                .data_mut(|d| d.insert_temp(egui::Id::new("kinforge-native-gl"), cc.gl.is_some()));
            assert!(cc.gl.is_some(), "native OpenGL required");
            let mut qa = Capture {
                views,
                app,
                output,
                index: 0,
                frames: 0,
                pending: false,
                start: Instant::now(),
                finished: false,
                results: String::new(),
            };
            qa.select();
            Ok(Box::new(qa))
        }),
    )
}
