#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod backup_settings;
mod bulk_media;
mod citation_picker;
mod desktop_style;
mod event_order;
mod evidence_studio;
mod proof_workspace;
use desktop_style::{apply_appearance, apply_desktop_style, Appearance, InterfaceScale};
mod family_tree;
mod fulltext_workspace;
mod geographic_globe;
mod geography;
mod historical_jurisdiction;
mod historical_raster;
mod locality_editor;
mod media_library;
#[cfg(feature = "native-qa")]
mod native_workspace_qa;
mod note_preview;
mod pdf_preview;
mod people_directory;
mod person_groups;
mod person_merge;
mod place_directory;
mod place_usage;
mod print_report;
mod problem_workspace;
mod profile;
mod recent_libraries;
mod repository_directory;
mod repository_identity;
mod research_dashboard;
mod selected_transfer;
mod spatial_mesh;
#[cfg(test)]
mod visual_qa;

use eframe::egui;
use kinforge_app::{Application, BackupReceipt, BackupRequest, NotesMatch};
use kinforge_config::Config;
use kinforge_core::models::*;
use kinforge_import_export::export_gedcom_file_report;
use kinforge_reports::{
    ancestor_report, descendant_report, family_group_sheet, individual_report, people_list_report,
};
use std::path::PathBuf;

fn main() -> eframe::Result {
    #[cfg(feature = "native-qa")]
    if std::env::args().nth(1).as_deref() == Some("--native-qa") {
        return native_workspace_qa::run();
    }
    let startup = match parse_startup_args(std::env::args().skip(1)) {
        Ok(value) => value,
        Err(error) => {
            eprintln!("Kinforge: {error}");
            std::process::exit(2);
        }
    };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1440.0, 960.0])
            .with_min_inner_size([900.0, 600.0])
            .with_title("Kinforge Family History"),
        renderer: eframe::Renderer::Glow,
        depth_buffer: 24,
        ..Default::default()
    };
    eframe::run_native(
        "Kinforge Family History",
        options,
        Box::new(move |cc| {
            apply_desktop_style(&cc.egui_ctx);
            cc.egui_ctx
                .data_mut(|d| d.insert_temp(egui::Id::new("kinforge-native-gl"), cc.gl.is_some()));
            let mut app = KinforgeApp::new();
            app.appearance_path =
                Config::default_config_path().map(|p| p.with_file_name("desktop-appearance"));
            if let Some(path) = &app.appearance_path {
                match Appearance::load(path) {
                    Ok(appearance) => app.appearance = appearance,
                    Err(error) => {
                        app.appearance_status = format!("Could not load saved appearance: {error}")
                    }
                }
            }
            apply_appearance(&cc.egui_ctx, app.appearance);
            if let Some(path) = app
                .appearance_path
                .as_ref()
                .map(|p| p.with_file_name("desktop-scale"))
            {
                match InterfaceScale::load(&path) {
                    Ok(scale) => app.interface_scale = scale,
                    Err(error) => {
                        app.scale_status = format!("Could not load saved interface scale: {error}")
                    }
                }
            }
            app.interface_scale.apply(&cc.egui_ctx);
            app.recent_history_path = Config::default_config_path()
                .map(|p| p.with_file_name("desktop-recent-libraries.json"));
            app.load_recent_history();
            app.apply_startup(startup);
            Ok(Box::new(app))
        }),
    )
}

// ── Tabs ───────────────────────────────────────────────────────────────────────

#[derive(Debug, PartialEq, Clone, Copy)]
enum Tab {
    People,
    FamilyTree,
    Research,
    Geography,
    Sources,
    Media,
    Places,
    Tasks,
    Evidence,
    Reports,
    ImportExport,
    Settings,
}

const WORKSPACE_GROUPS: &[(&str, &[(Tab, &str)])] = &[
    (
        "FAMILY",
        &[
            (Tab::People, "People"),
            (Tab::FamilyTree, "Family tree"),
            (Tab::Geography, "World globe & map"),
            (Tab::Places, "Places"),
        ],
    ),
    (
        "RESEARCH",
        &[
            (Tab::Research, "Research overview"),
            (Tab::Evidence, "Evidence"),
            (Tab::Sources, "Sources"),
            (Tab::Media, "Documents"),
            (Tab::Tasks, "Research tasks"),
        ],
    ),
    (
        "LIBRARY",
        &[
            (Tab::Reports, "Reports"),
            (Tab::ImportExport, "Import / export"),
            (Tab::Settings, "Settings"),
        ],
    ),
];

impl Tab {
    /// Keyboard and pointer navigation use the same visible workspace order.
    fn adjacent(self, reverse: bool) -> Self {
        let count = WORKSPACE_GROUPS
            .iter()
            .map(|(_, tabs)| tabs.len())
            .sum::<usize>();
        let tabs = || {
            WORKSPACE_GROUPS
                .iter()
                .flat_map(|(_, tabs)| tabs.iter().map(|(tab, _)| *tab))
        };
        let index = tabs()
            .position(|tab| tab == self)
            .expect("every workspace must be in navigation");
        let next = if reverse {
            (index + count - 1) % count
        } else {
            (index + 1) % count
        };
        tabs().nth(next).expect("wrapped workspace index")
    }
}

#[derive(Debug)]
struct Startup {
    database: Option<String>,
    config: Option<PathBuf>,
    tab: Tab,
    source: Option<SourceId>,
    spatial: bool,
    globe: bool,
}

/// Explicit database/view links do not create databases on misspelled paths.
fn parse_startup_args(args: impl IntoIterator<Item = String>) -> Result<Startup, String> {
    let mut startup = Startup {
        database: None,
        config: None,
        tab: Tab::People,
        source: None,
        spatial: false,
        globe: false,
    };
    let mut tab_seen = false;
    let mut args = args.into_iter();
    while let Some(flag) = args.next() {
        match flag.as_str() {
            "--config" if startup.config.is_none() => {
                startup.config = Some(PathBuf::from(
                    args.next().ok_or("--config requires a file path")?,
                ));
            }
            "--db" if startup.database.is_none() => {
                let path = args.next().ok_or("--db requires a file path")?;
                if path.trim().is_empty() {
                    return Err("Database path is empty".into());
                }
                startup.database = Some(path);
            }
            "--tab" if !tab_seen => {
                let name = args.next().ok_or("--tab requires a view name")?;
                startup.tab = match name.as_str() {
                    "people" => Tab::People,
                    "tree" => Tab::FamilyTree,
                    "spatial" => {
                        startup.spatial = true;
                        Tab::FamilyTree
                    }
                    "research" => Tab::Research,
                    "map" => Tab::Geography,
                    "globe" => {
                        startup.globe = true;
                        Tab::Geography
                    }
                    "sources" => Tab::Sources,
                    "media" => Tab::Media,
                    "places" => Tab::Places,
                    "tasks" => Tab::Tasks,
                    "evidence" => Tab::Evidence,
                    "reports" => Tab::Reports,
                    "import-export" => Tab::ImportExport,
                    "settings" => Tab::Settings,
                    _ => return Err(format!("Unknown view {name}")),
                };
                tab_seen = true;
            }
            "--source" if startup.source.is_none() => {
                let id = args.next().ok_or("--source requires a full source UUID")?;
                startup.source = Some(SourceId::from_str(&id).map_err(|_| "Invalid source UUID")?);
            }
            _ => return Err(format!("Unknown or repeated argument {flag}")),
        }
    }
    if startup.database.is_none() && (tab_seen || startup.source.is_some()) {
        return Err("A view or source link requires --db".into());
    }
    if startup.source.is_some() {
        if tab_seen && startup.tab != Tab::Sources {
            return Err("--source requires the sources view".into());
        }
        startup.tab = Tab::Sources;
    }
    Ok(startup)
}

// ── Forms ─────────────────────────────────────────────────────────────────────

#[derive(Default)]
struct PersonForm {
    relative_to: Option<PersonId>,
    relative_kind: Option<RelativeKind>,
    relationship_notes: String,
    given: String,
    surname: String,
    sex: String,
    notes: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RelativeKind {
    Parent,
    Child,
    Partner,
    Sibling,
    HalfSibling,
    AdoptiveParent,
    AdoptedChild,
    StepParent,
    StepChild,
    FosterParent,
    FosterChild,
    Godparent,
    Godchild,
}
impl RelativeKind {
    const ALL: [Self; 13] = [
        Self::Parent,
        Self::Child,
        Self::Partner,
        Self::Sibling,
        Self::HalfSibling,
        Self::AdoptiveParent,
        Self::AdoptedChild,
        Self::StepParent,
        Self::StepChild,
        Self::FosterParent,
        Self::FosterChild,
        Self::Godparent,
        Self::Godchild,
    ];
    fn label(self) -> &'static str {
        match self {
            Self::Parent => "Biological parent",
            Self::Child => "Biological child",
            Self::Partner => "Spouse / partner",
            Self::Sibling => "Full sibling",
            Self::HalfSibling => "Half sibling",
            Self::AdoptiveParent => "Adoptive parent",
            Self::AdoptedChild => "Adopted child",
            Self::StepParent => "Step-parent",
            Self::StepChild => "Stepchild",
            Self::FosterParent => "Foster parent",
            Self::FosterChild => "Foster child",
            Self::Godparent => "Godparent",
            Self::Godchild => "Godchild",
        }
    }
    fn relationship(self) -> (RelationshipType, bool) {
        match self {
            Self::Parent => (RelationshipType::ParentChild, true),
            Self::Child => (RelationshipType::ParentChild, false),
            Self::Partner => (RelationshipType::Spouse, false),
            Self::Sibling => (RelationshipType::Sibling, false),
            Self::HalfSibling => (RelationshipType::HalfSibling, false),
            Self::AdoptiveParent => (RelationshipType::AdoptiveParent, true),
            Self::AdoptedChild => (RelationshipType::AdoptiveParent, false),
            Self::StepParent => (RelationshipType::StepParent, true),
            Self::StepChild => (RelationshipType::StepParent, false),
            Self::FosterParent => (RelationshipType::Foster, true),
            Self::FosterChild => (RelationshipType::Foster, false),
            Self::Godparent => (RelationshipType::Godparent, true),
            Self::Godchild => (RelationshipType::Godparent, false),
        }
    }
}

#[derive(Default)]
struct EventForm {
    event_type: String,
    date_str: String,
    place_id: Option<PlaceId>,
    new_place: String,
    notes: String,
}

struct PlaceEdit {
    original: Option<Place>,
    draft: Place,
    lat: String,
    lon: String,
}
impl PlaceEdit {
    fn new(original: Option<Place>) -> Self {
        let draft = original.clone().unwrap_or_else(|| Place::new(""));
        let lat = draft.latitude.map(|n| n.to_string()).unwrap_or_default();
        let lon = draft.longitude.map(|n| n.to_string()).unwrap_or_default();
        Self {
            original,
            draft,
            lat,
            lon,
        }
    }
    fn updated(&self) -> Result<Place, String> {
        fn number(s: &str) -> Result<Option<f64>, String> {
            if s.trim().is_empty() {
                return Ok(None);
            }
            let n = s
                .trim()
                .parse::<f64>()
                .map_err(|_| "Invalid coordinate".to_string())?;
            if !n.is_finite() {
                return Err("Coordinate must be finite".into());
            }
            Ok(Some(n))
        }
        let mut draft = self.draft.clone();
        draft.latitude = number(&self.lat)?;
        draft.longitude = number(&self.lon)?;
        kinforge_core::validation::validate_place(&draft).map_err(|e| e.to_string())?;
        Ok(draft)
    }
}

fn place_label(places: &[Place], id: &PlaceId) -> String {
    let mut parts = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut next = Some(id.clone());
    while let Some(id) = next {
        if !seen.insert(id.clone()) {
            parts.push("[cycle]".into());
            break;
        }
        match places.iter().find(|p| p.id == id) {
            Some(p) => {
                parts.push(p.name.clone());
                next = p.parent_id.clone();
            }
            None => {
                parts.push(format!("[missing {id}]"));
                break;
            }
        }
    }
    parts.join(", ")
}

struct RepositoryAdditionDraft {
    sources: Vec<Source>,
    details: String,
    provenance: String,
    review: Option<kinforge_app::RepositoryAdditionReview>,
    acknowledged: bool,
}

struct SourceEdit {
    original: Option<Source>,
    template: Option<kinforge_core::models::source_template::SourceTemplate>,
    draft: Source,
    year_text: String,
}
impl SourceEdit {
    fn new(original: Option<Source>) -> Self {
        let draft = original.clone().unwrap_or_else(|| Source::new(""));
        let year_text = draft.year.map(|y| y.to_string()).unwrap_or_default();
        Self {
            original,
            template: None,
            draft,
            year_text,
        }
    }
    fn from_bibliography(source: &Source) -> Self {
        let draft = kinforge_core::models::source_template::bibliographic_draft(source);
        let year_text = draft.year.map(|year| year.to_string()).unwrap_or_default();
        Self {
            original: None,
            template: None,
            draft,
            year_text,
        }
    }
    fn updated(&self) -> Result<Source, String> {
        let mut source = self.draft.clone();
        source.year = parse_source_year(&self.year_text)?;
        Ok(source)
    }
}

fn parse_source_year(text: &str) -> Result<Option<i32>, String> {
    if text.trim().is_empty() {
        return Ok(None);
    }
    let year = text
        .trim()
        .parse::<i32>()
        .map_err(|_| "Source year must be a whole number or blank".to_string())?;
    if !(1..=2100).contains(&year) {
        return Err("Source year must be between 1 and 2100".into());
    }
    Ok(Some(year))
}

struct CitationEdit {
    original: Option<Citation>,
    reuse: Option<(Citation, Event)>,
    picker: Option<citation_picker::Picker>,
    reuse_id: String,
    reuse_error: String,
    event_id: EventId,
    source_id: Option<SourceId>,
    page: Option<String>,
    confidence: ConfidenceLevel,
    notes: Option<String>,
}
impl CitationEdit {
    fn new(event_id: EventId, original: Option<Citation>) -> Self {
        Self {
            source_id: original.as_ref().map(|c| c.source_id.clone()),
            page: original.as_ref().and_then(|c| c.page.clone()),
            confidence: original
                .as_ref()
                .map(|c| c.confidence.clone())
                .unwrap_or_default(),
            notes: original.as_ref().and_then(|c| c.notes.clone()),
            original,
            reuse: None,
            picker: None,
            reuse_id: String::new(),
            reuse_error: String::new(),
            event_id,
        }
    }

    fn select_reuse(&mut self, app: &Application, id: &str) -> kinforge_core::KinforgeResult<()> {
        let citation_id = CitationId::from_str(id).map_err(|_| {
            kinforge_core::KinforgeError::Validation("Enter the exact citation UUID".into())
        })?;
        let citation = app.get_citation(&citation_id)?;
        let destination = app.get_event(&self.event_id)?;
        if citation.event_id == destination.id {
            return Err(kinforge_core::KinforgeError::Validation(
                "Select a citation from a different event".into(),
            ));
        }
        app.get_source(&citation.source_id)?;
        self.apply_reuse(citation, destination);
        Ok(())
    }

    fn apply_reuse(&mut self, citation: Citation, destination: Event) {
        self.reuse_id = citation.id.to_string();
        self.reuse_error.clear();
        self.picker = None;
        self.source_id = Some(citation.source_id.clone());
        self.page = citation.page.clone();
        self.notes = citation.notes.clone();
        // Confidence is specific to the destination evidence, not the template.
        self.confidence = ConfidenceLevel::Secondary;
        self.reuse = Some((citation, destination));
    }
}

struct OriginalImport {
    source_id: SourceId,
    title: String,
    path: String,
    kind: MediaType,
}

/// Keep the typed date and event type when their displayed text is unchanged.
struct EventEdit {
    original: Event,
    draft: Event,
    date_text: String,
    original_date_text: String,
    event_type_text: String,
    original_type_text: String,
}

impl EventEdit {
    fn new(event: Event) -> Self {
        let date = event
            .date
            .as_ref()
            .map(ToString::to_string)
            .unwrap_or_default();
        let kind = event.event_type.to_string();
        Self {
            draft: event.clone(),
            original: event,
            date_text: date.clone(),
            original_date_text: date,
            event_type_text: kind.clone(),
            original_type_text: kind,
        }
    }
    fn updated(&self) -> Event {
        let mut value = self.draft.clone();
        if self.date_text != self.original_date_text {
            value.date = parse_date(&self.date_text);
        }
        if self.event_type_text != self.original_type_text {
            value.event_type = parse_event_type(&self.event_type_text);
        }
        value
    }
}

// ── App state ─────────────────────────────────────────────────────────────────

enum BackupWork {
    Ordinary(BackupRequest),
    Copy {
        source: PathBuf,
        destination: PathBuf,
    },
    Restore {
        source: PathBuf,
        destination: PathBuf,
    },
    Settings(Box<backup_settings::SaveRequest>),
}
enum BackupOutcome {
    Ordinary(BackupReceipt),
    Copy(PathBuf),
    Restore(PathBuf),
    Settings(kinforge_config::BackupPolicy),
}
impl BackupWork {
    fn execute(self) -> Result<BackupOutcome, String> {
        match self {
            Self::Settings(request) => (*request)
                .execute()
                .map(BackupOutcome::Settings)
                .map_err(|e| e.to_string()),
            Self::Ordinary(request) => request
                .execute()
                .map(BackupOutcome::Ordinary)
                .map_err(|e| e.to_string()),
            Self::Copy {
                source,
                destination,
            } => Application::restore_backup_to(&source, &destination)
                .map(|_| BackupOutcome::Copy(destination))
                .map_err(|e| e.to_string()),
            Self::Restore {
                source,
                destination,
            } => Application::restore_backup_to(&source, &destination)
                .map(|_| BackupOutcome::Restore(destination))
                .map_err(|e| e.to_string()),
        }
    }
}
type BackupJob = std::thread::JoinHandle<Result<BackupOutcome, String>>;

fn format_elapsed_backup(elapsed: std::time::Duration) -> String {
    let seconds = elapsed.as_secs();
    format!("Elapsed: {}:{:02}", seconds / 60, seconds % 60)
}

fn source_matches(source: &Source, query: &str) -> bool {
    let fields = [
        Some(source.title.as_str()),
        source.author.as_deref(),
        source.publication.as_deref(),
        source.repository.as_deref(),
        source.notes.as_deref(),
    ];
    let fields: Vec<_> = fields
        .into_iter()
        .flatten()
        .map(str::to_lowercase)
        .collect();
    let year = source.year.map(|y| y.to_string());
    query.split_whitespace().all(|word| {
        fields.iter().any(|field| field.contains(word))
            || year.as_deref().is_some_and(|y| y.contains(word))
    })
}
struct LibrarySwitch {
    target: PathBuf,
    create_new: bool,
    require_backup: bool,
}

struct KinforgeApp {
    app: Option<Application>,
    open_error: Option<String>,
    db_path_str: String,
    library_dialog: bool,
    library_target: String,
    library_error: Option<String>,
    library_switch: Option<LibrarySwitch>,
    selected_transfer: Option<selected_transfer::Workspace>,
    recent_libraries: Vec<PathBuf>,
    recent_history_path: Option<PathBuf>,
    remember_recent_libraries: bool,
    recent_history_error: Option<String>,

    current_tab: Tab,
    immersive_workspace: bool,
    appearance: Appearance,
    appearance_path: Option<PathBuf>,
    appearance_status: String,
    interface_scale: InterfaceScale,
    scale_status: String,

    // People
    people: Vec<Person>,
    people_search: String,
    people_directory: people_directory::Directory,
    person_groups: person_groups::Workspace,
    family_tree: family_tree::Tree,
    tree_search: String,
    portrait: profile::Portrait,
    profile_research: profile::Research,
    dashboard: research_dashboard::Dashboard,
    fulltext: fulltext_workspace::Workspace,
    show_fulltext: bool,
    show_problems: bool,
    problems: problem_workspace::Workspace,
    geography: geography::Geography,
    selected_person_id: Option<PersonId>,
    history_current: Option<PersonId>,
    person_back: Vec<PersonId>,
    person_forward: Vec<PersonId>,
    profile_jump: Option<&'static str>,
    confirm_delete_person: Option<PersonId>,
    merge_dialog: Option<person_merge::Dialog>,
    edit_person: Option<(Person, Person)>,
    edit_event: Option<EventEdit>,
    edit_relationship: Option<(Relationship, Relationship)>,
    edit_rel_search: [String; 2],
    delete_relationship: Option<Relationship>,
    event_owner: Option<PersonId>,
    relationship_owner: Option<PersonId>,
    person_events: Vec<Event>,
    person_relationships: Vec<Relationship>,
    show_add_person: bool,
    person_form: PersonForm,
    show_add_event: bool,
    event_form: EventForm,
    show_add_relationship: bool,
    rel_person2_id_str: String,
    relationship_search: String,
    rel_type_str: String,
    rel_reverse: bool,
    place_edit: Option<PlaceEdit>,
    place_filter: String,
    place_directory: place_directory::Directory,
    place_name_only: bool,
    place_usage: Option<place_usage::Usage>,
    place_jurisdiction_editor: historical_jurisdiction::Editor,
    locality_editor: locality_editor::Editor,
    place_merge_review: Option<kinforge_app::PlaceMergeReview>,
    place_merge_acknowledged: bool,
    rel_notes: String,
    status_msg: String,

    // Sources
    sources: Vec<Source>,
    sources_search: String,
    repository_directory_open: bool,
    repository_query: String,
    repository_filter: Option<Option<String>>,
    repository_addition: Option<RepositoryAdditionDraft>,
    repository_record_edit: Option<repository_identity::Edit>,
    repository_identity_filter: Option<RepositoryId>,
    selected_source: Option<SourceId>,
    source_edit: Option<SourceEdit>,
    citation_event: Option<EventId>,
    citation_edit: Option<CitationEdit>,
    original_import: Option<OriginalImport>,
    original_export: Option<(MediaId, String)>,
    media_library: media_library::Library,
    task_edit: Option<(Option<Task>, Task)>,
    claim_edit: Option<(Option<EvidenceClaim>, EvidenceClaim)>,
    claim_filter: String,
    evidence_compare: bool,
    evidence_studio: evidence_studio::Studio,
    proof_workspace: proof_workspace::Workspace,
    claim_person_only: bool,
    task_person_only: bool,

    // Reports
    report_output: String,
    report_print_path: String,
    report_print_status: String,
    report_person_id_str: String,
    report_generations_str: String,

    // Notes search
    notes_search_query: String,
    notes_search_results: Vec<NotesMatch>,

    // Import / Export
    import_path_str: String,
    export_path_str: String,
    ie_status: String,
    backup_status: String,
    backup_source: String,
    backup_destination: String,
    startup_config: Option<PathBuf>,
    backup_settings: Option<backup_settings::Editor>,
    settings_saving: bool,
    backup_next_check: std::time::Instant,
    backup_job: Option<BackupJob>,
    backup_started_at: Option<std::time::Instant>,
    backup_on_open_pending: bool,
    closing_for_backup: bool,
    backup_error: Option<String>,
    backup_close_prompt: bool,
    close_without_backup: bool,
}

impl KinforgeApp {
    fn new() -> Self {
        Self {
            app: None,
            open_error: None,
            db_path_str: "kinforge.db".to_string(),
            library_dialog: false,
            library_target: String::new(),
            library_error: None,
            library_switch: None,
            selected_transfer: None,
            recent_libraries: Vec::new(),
            recent_history_path: None,
            remember_recent_libraries: false,
            recent_history_error: None,
            current_tab: Tab::People,
            immersive_workspace: false,
            appearance: Appearance::default(),
            appearance_path: None,
            appearance_status: String::new(),
            interface_scale: InterfaceScale::Standard,
            scale_status: String::new(),
            people: Vec::new(),
            people_search: String::new(),
            people_directory: people_directory::Directory::default(),
            person_groups: person_groups::Workspace::default(),
            family_tree: family_tree::Tree::default(),
            tree_search: String::new(),
            portrait: profile::Portrait::default(),
            profile_research: profile::Research::default(),
            dashboard: research_dashboard::Dashboard::default(),
            fulltext: fulltext_workspace::Workspace::default(),
            show_fulltext: false,
            show_problems: false,
            problems: problem_workspace::Workspace::default(),
            geography: geography::Geography::default(),
            selected_person_id: None,
            history_current: None,
            person_back: Vec::new(),
            person_forward: Vec::new(),
            profile_jump: None,
            confirm_delete_person: None,
            merge_dialog: None,
            edit_person: None,
            edit_event: None,
            edit_relationship: None,
            edit_rel_search: Default::default(),
            delete_relationship: None,
            event_owner: None,
            relationship_owner: None,
            person_events: Vec::new(),
            person_relationships: Vec::new(),
            show_add_person: false,
            person_form: PersonForm::default(),
            show_add_event: false,
            event_form: EventForm::default(),
            show_add_relationship: false,
            rel_person2_id_str: String::new(),
            relationship_search: String::new(),
            rel_type_str: "ParentChild".to_string(),
            rel_reverse: false,
            place_edit: None,
            place_filter: String::new(),
            place_directory: Default::default(),
            place_name_only: false,
            place_usage: None,
            place_jurisdiction_editor: Default::default(),
            locality_editor: Default::default(),
            place_merge_review: None,
            place_merge_acknowledged: false,
            rel_notes: String::new(),
            status_msg: String::new(),
            sources: Vec::new(),
            sources_search: String::new(),
            repository_directory_open: false,
            repository_query: String::new(),
            repository_filter: None,
            repository_addition: None,
            repository_record_edit: None,
            repository_identity_filter: None,
            selected_source: None,
            source_edit: None,
            citation_event: None,
            citation_edit: None,
            original_import: None,
            original_export: None,
            media_library: media_library::Library::default(),
            task_edit: None,
            claim_edit: None,
            claim_filter: String::new(),
            evidence_compare: false,
            evidence_studio: evidence_studio::Studio::default(),
            proof_workspace: proof_workspace::Workspace::default(),
            claim_person_only: false,
            task_person_only: false,
            report_output: String::new(),
            report_print_path: String::new(),
            report_print_status: String::new(),
            report_person_id_str: String::new(),
            report_generations_str: "4".to_string(),
            notes_search_query: String::new(),
            notes_search_results: Vec::new(),
            import_path_str: String::new(),
            export_path_str: String::new(),
            ie_status: String::new(),
            backup_status: String::new(),
            backup_source: String::new(),
            backup_destination: String::new(),
            startup_config: None,
            backup_settings: None,
            settings_saving: false,
            backup_next_check: std::time::Instant::now(),
            backup_job: None,
            backup_started_at: None,
            backup_on_open_pending: false,
            closing_for_backup: false,
            backup_error: None,
            backup_close_prompt: false,
            close_without_backup: false,
        }
    }

    fn apply_startup(&mut self, startup: Startup) {
        self.startup_config = startup.config;
        let config = match self.load_configuration() {
            Ok(config) => config,
            Err(e) => {
                self.open_error = Some(e.to_string());
                return;
            }
        };
        self.db_path_str = config.database_path.display().to_string();
        if let Some(database) = startup.database {
            self.db_path_str = database;
            if !std::path::Path::new(&self.db_path_str).is_file() {
                self.open_error = Some("Explicit database file does not exist. Use Create new empty library to create a database deliberately.".into());
                return;
            }
            self.open_db();
            if let Some(app) = &self.app {
                self.current_tab = startup.tab;
                if startup.globe {
                    self.geography.open_globe();
                } else if startup.tab == Tab::Geography {
                    self.geography.open_map();
                }
                if startup.spatial {
                    self.family_tree.open_spatial();
                }
                if let Some(id) = startup.source {
                    match app.get_source(&id) {
                        Ok(_) => self.selected_source = Some(id),
                        Err(error) => self.status_msg = error.to_string(),
                    }
                }
            }
        }
    }

    fn load_configuration(&self) -> Result<Config, kinforge_core::KinforgeError> {
        match &self.startup_config {
            Some(path) => Config::load(path),
            None => Config::load_user(),
        }
    }

    fn load_recent_history(&mut self) {
        if let Some(path) = &self.recent_history_path {
            match recent_libraries::load(path) {
                Ok(Some(paths)) => {
                    self.recent_libraries = paths;
                    self.remember_recent_libraries = true;
                }
                Ok(None) => {}
                Err(e) => {
                    self.recent_history_error =
                        Some(format!("Cannot load local library history: {e}"))
                }
            }
        }
    }

    fn write_recent_history(&mut self, enabled: bool, include_current: bool) -> bool {
        let Some(path) = &self.recent_history_path else {
            return false;
        };
        let mut paths = self.recent_libraries.clone();
        if include_current {
            if let Some(app) = &self.app {
                paths.insert(0, app.config.database_path.clone());
            }
        }
        match recent_libraries::save(path, enabled, &paths) {
            Ok(()) => {
                self.remember_recent_libraries = enabled;
                self.recent_history_error = None;
                true
            }
            Err(e) => {
                self.recent_history_error =
                    Some(format!("Could not save local library history: {e}"));
                false
            }
        }
    }

    fn forget_recent_history(&mut self) {
        let previous = std::mem::take(&mut self.recent_libraries);
        // An unreadable preference is not consent to retain its paths.
        // Explicit clearing must also reset a damaged on-disk preference,
        // without enabling history that was not opted into.
        if (self.remember_recent_libraries || self.recent_history_error.is_some())
            && !self.write_recent_history(self.remember_recent_libraries, false)
        {
            self.recent_libraries = previous;
        }
    }

    fn open_db(&mut self) {
        self.open_db_mode(false);
    }

    fn open_db_mode(&mut self, existing_current_only: bool) {
        self.startup_library_action(existing_current_only, false);
    }

    fn startup_library_action(&mut self, existing_current_only: bool, create: bool) {
        if self.app.is_some() {
            self.open_error = Some("Use the active library selector to change libraries.".into());
            return;
        }
        let path = PathBuf::from(self.db_path_str.trim());
        if self.db_path_str.trim().is_empty() {
            self.open_error = Some("Database path is required".into());
            return;
        }
        let mut config = match self.load_configuration() {
            Ok(config) => config,
            Err(e) => {
                self.open_error = Some(e.to_string());
                return;
            }
        };
        config.database_path = path;
        let opened = if create {
            Application::create_new_desktop(config)
        } else if existing_current_only {
            Application::open_existing_desktop(config)
        } else {
            Application::open_existing_migrating_desktop(config)
        };
        match opened {
            Ok(a) => {
                self.open_error = None;
                self.backup_on_open_pending = a.config.backup_on_open;
                self.backup_next_check = std::time::Instant::now()
                    + std::time::Duration::from_secs(
                        u64::from(a.config.automatic_backup_minutes.max(1)) * 60,
                    );
                self.backup_error = None;
                self.media_library = media_library::Library::default();
                self.proof_workspace = proof_workspace::Workspace::default();
                self.profile_research.invalidate();
                self.merge_dialog = None;
                self.backup_settings = None;
                self.settings_saving = false;
                self.family_tree.invalidate_portraits();
                self.fulltext = fulltext_workspace::Workspace::default();
                self.show_problems = false;
                self.problems = problem_workspace::Workspace::default();
                self.selected_person_id = None;
                self.history_current = None;
                self.person_back.clear();
                self.person_forward.clear();
                self.person_events.clear();
                self.person_relationships.clear();
                self.people_search.clear();
                self.people_directory = people_directory::Directory::default();
                self.person_groups = person_groups::Workspace::default();
                self.recent_libraries
                    .retain(|p| p != &a.config.database_path);
                self.place_directory = Default::default();
                self.place_usage = None;
                self.place_filter.clear();
                self.place_name_only = false;
                self.repository_directory_open = false;
                self.repository_query.clear();
                self.repository_filter = None;
                self.repository_identity_filter = None;
                self.repository_record_edit = None;
                self.app = Some(a);
                if self.remember_recent_libraries {
                    self.write_recent_history(true, true);
                }
                self.refresh_people();
                self.refresh_sources();
                self.status_msg = "Database opened.".to_string();
            }
            Err(e) => {
                self.open_error = Some(e.to_string());
            }
        }
    }

    fn request_library_switch(&mut self, target: &std::path::Path) -> Result<(), String> {
        self.request_library_change(target, false)
    }

    fn request_library_change(
        &mut self,
        target: &std::path::Path,
        create_new: bool,
    ) -> Result<(), String> {
        if self.has_open_editor()
            || self.backup_job.is_some()
            || self.closing_for_backup
            || self.library_switch.is_some()
        {
            return Err(
                "Finish or cancel editors and backup work before switching libraries.".into(),
            );
        }
        let app = self.app.as_ref().ok_or("No library is open")?;
        if !app.database().is_file_backed() {
            return Err("Library switching requires a file-backed library.".into());
        }
        let target = if create_new {
            let parent = target
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(std::path::Path::new("."))
                .canonicalize()
                .map_err(|e| format!("Cannot locate destination folder: {e}"))?;
            if !parent.is_dir() {
                return Err("Choose an existing folder.".into());
            }
            let path = parent.join(target.file_name().ok_or("Enter a new .db filename.")?);
            match std::fs::symlink_metadata(&path) {
                Ok(_) => {
                    return Err(
                        "A file already exists at this destination. Choose a new filename.".into(),
                    )
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.to_string()),
            }
            path
        } else {
            let path = target
                .canonicalize()
                .map_err(|e| format!("Cannot locate library: {e}"))?;
            if !path.is_file() {
                return Err("Select an existing local library file.".into());
            }
            path
        };
        if target == app.config.database_path {
            return Err("This library is already open.".into());
        }
        let backup_root = app
            .config
            .database_path
            .parent()
            .ok_or("Current library has no parent")?
            .join("backups");
        if target.starts_with(&backup_root) {
            return Err("Restore a backup to a separate local library before opening it.".into());
        }
        self.library_switch = Some(LibrarySwitch {
            target,
            create_new,
            require_backup: app.config.backup_on_close || self.backup_on_open_pending,
        });
        self.library_dialog = false;
        self.library_error = None;
        Ok(())
    }

    fn finish_library_switch(&mut self, request: LibrarySwitch) -> Result<(), String> {
        let app = self.app.as_ref().ok_or("Current library is unavailable")?;
        let mut config = app.config.clone();
        let previous = config.database_path.clone();
        config.database_path = request.target;
        let next = if request.create_new {
            Application::create_new_desktop(config)
        } else {
            Application::open_existing_desktop(config)
        }
        .map_err(|e| e.to_string())?;
        let people = next.list_people().map_err(|e| e.to_string())?;
        let sources = next.list_sources().map_err(|e| e.to_string())?;
        next.list_person_groups().map_err(|e| e.to_string())?;
        let mut fresh = Self::new();
        fresh.appearance = self.appearance;
        fresh.appearance_path = self.appearance_path.clone();
        fresh.interface_scale = self.interface_scale;
        fresh.startup_config = self.startup_config.clone();
        fresh.recent_history_path = self.recent_history_path.clone();
        fresh.remember_recent_libraries = self.remember_recent_libraries;
        fresh.recent_history_error = self.recent_history_error.take();
        fresh.recent_libraries = std::mem::take(&mut self.recent_libraries);
        fresh
            .recent_libraries
            .retain(|p| p != &previous && p != &next.config.database_path);
        fresh.recent_libraries.insert(0, previous);
        fresh
            .recent_libraries
            .truncate(recent_libraries::MAX_RECENT);
        fresh.db_path_str = next.config.database_path.display().to_string();
        fresh.backup_on_open_pending = next.config.backup_on_open;
        fresh.backup_next_check = std::time::Instant::now()
            + std::time::Duration::from_secs(
                u64::from(next.config.automatic_backup_minutes.max(1)) * 60,
            );
        fresh.person_groups.refresh(&next);
        fresh.people = people;
        fresh.sources = sources;
        fresh.app = Some(next);
        fresh.status_msg = "Library switched. Previous library remains unchanged.".into();
        *self = fresh;
        if self.remember_recent_libraries {
            self.write_recent_history(true, true);
        }
        Ok(())
    }

    /// Suspend edits until the current library's required backup succeeds.
    fn library_switch_barrier(&mut self, root: &mut egui::Ui) -> bool {
        if self.library_switch.is_none() {
            return false;
        }
        let ctx = root.ctx().clone();
        if ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }
        let fail = if let Some(Err(error)) = self.finish_backup_job() {
            Some(error)
        } else if self.backup_job.is_none() {
            let required = self
                .library_switch
                .as_ref()
                .is_some_and(|r| r.require_backup);
            let queued = if required {
                self.queue_ordinary_backup(self.backup_on_open_pending)
            } else {
                Ok(false)
            };
            match queued {
                Ok(true) => {
                    self.backup_on_open_pending = false;
                    None
                }
                Ok(false) => {
                    let request = self.library_switch.take().expect("pending switch");
                    match self.finish_library_switch(request) {
                        Ok(()) => {
                            // Reset retained widget state as well as the model:
                            // text edit undo buffers and other temporary UI data
                            // must not cross library boundaries.
                            ctx.memory_mut(|memory| {
                                let options = memory.options.clone();
                                let renderer = egui::Id::new("kinforge-native-gl");
                                let native_gl = memory.data.get_temp::<bool>(renderer);
                                *memory = egui::Memory::default();
                                memory.options = options;
                                if let Some(available) = native_gl {
                                    memory.data.insert_temp(renderer, available);
                                }
                            });
                            egui::CentralPanel::default().show_inside(root, |ui| {
                                ui.label("Library opened.");
                            });
                            ctx.request_repaint();
                            return true;
                        }
                        Err(error) => Some(error),
                    }
                }
                Err(error) => Some(error),
            }
        } else {
            None
        };
        if let Some(error) = fail {
            if self
                .library_switch
                .as_ref()
                .is_some_and(|r| r.require_backup)
            {
                self.backup_on_open_pending = true;
            }
            self.library_switch = None;
            self.library_dialog = true;
            self.library_error = Some(format!("Library not switched: {error}"));
            return false;
        }
        if let Some(request) = &self.library_switch {
            let mut cancel = false;
            egui::CentralPanel::default().show_inside(root, |ui| {
                ui.heading("Switching library");
                ui.label(request.target.display().to_string());
                ui.spinner();
                ui.label(
                    "Finishing required verified backup of the current library before switching.",
                );
                if let Some(started) = self.backup_started_at {
                    ui.label(format_elapsed_backup(started.elapsed()));
                }
                cancel = ui.button("Keep current library").clicked();
            });
            if cancel {
                self.library_switch = None;
                self.library_dialog = false;
                self.status_msg =
                    "Library switch cancelled. Any existing backup will finish normally.".into();
            }
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
            return true;
        }
        false
    }

    fn library_switch_window(&mut self, ctx: &egui::Context) {
        if !self.library_dialog {
            return;
        }
        let mut open = true;
        let mut submit = false;
        let mut create = false;
        let mut remember = self.remember_recent_libraries;
        let mut forget = false;
        let blocked = self.has_open_editor() || self.backup_job.is_some();
        egui::Window::new("Switch local library")
            .id(egui::Id::new("library-switch"))
            .open(&mut open).collapsible(false).default_width(460.0).show(ctx, |ui| {
                ui.label("Open an existing current-schema Kinforge library. The current library stays open until the switch succeeds.");
                ui.small("The current backup policy applies. To start a separate empty library, enter a new .db path and choose Create new library. Existing files are never overwritten.");
                ui.label("Database file");
                ui.text_edit_singleline(&mut self.library_target);
                if !self.recent_libraries.is_empty() {
                    ui.label(if self.remember_recent_libraries { "Recent local libraries" } else { "Recently opened in this session" });
                    egui::ScrollArea::vertical().max_height(150.0).show(ui, |ui| {
                        for path in &self.recent_libraries {
                            if ui.button(path.display().to_string()).clicked() {
                                self.library_target = path.display().to_string();
                            }
                        }
                    });
                }
                if self.recent_history_path.is_some() {
                    tracked_control(ui.checkbox(&mut remember,"Remember recent libraries on this device"), "library:remember");
                }
                forget = tracked_control(ui.button("Clear recent library list"), "library:forget").clicked();
                if let Some(error) = &self.recent_history_error { ui.label(error); }
                if let Some(error) = &self.library_error { ui.label(error); }
                if blocked { ui.label("Finish editors and backup work before switching."); }
                ui.horizontal_wrapped(|ui| {
                    let ready = !blocked && !self.library_target.trim().is_empty();
                    submit = tracked_control(ui.add_enabled(ready,egui::Button::new("Open selected library")), "library:confirm").clicked();
                    create = tracked_control(ui.add_enabled(ready,egui::Button::new("Create new empty library")), "library:create").clicked();
                });
            });
        self.library_dialog = open;
        if remember != self.remember_recent_libraries {
            self.write_recent_history(remember, true);
        }
        if forget {
            self.forget_recent_history();
        }
        if submit || create {
            let target = PathBuf::from(self.library_target.trim());
            let result = if create {
                self.request_library_change(&target, true)
            } else {
                self.request_library_switch(&target)
            };
            if let Err(error) = result {
                self.library_error = Some(error);
            }
        }
    }

    fn refresh_people(&mut self) {
        if let Some(app) = &self.app {
            match app.list_people() {
                Ok(records) => {
                    self.people = records;
                    self.people_directory.invalidate();
                    self.person_groups.refresh(app);
                    let valid: std::collections::HashSet<_> =
                        self.people.iter().map(|person| &person.id).collect();
                    self.person_back.retain(|id| valid.contains(id));
                    self.person_forward.retain(|id| valid.contains(id));
                    if self
                        .history_current
                        .as_ref()
                        .is_some_and(|id| !valid.contains(id))
                    {
                        self.history_current = None;
                    }
                }
                Err(e) => self.status_msg = format!("Cannot read people: {e}"),
            }
        }
    }

    fn refresh_sources(&mut self) {
        if let Some(app) = &self.app {
            match app.list_sources() {
                Ok(records) => self.sources = records,
                Err(e) => self.status_msg = format!("Cannot read sources: {e}"),
            }
        }
    }

    // Record the final exact-ID selection from any workspace. History is
    // session-local, bounded, and never touches the genealogy database.
    fn observe_person_selection(&mut self) {
        let next = self.selected_person_id.clone();
        if next == self.history_current {
            return;
        }
        if let Some(previous) = self.history_current.take() {
            if self.people.iter().any(|person| person.id == previous)
                && self.person_back.last() != Some(&previous)
            {
                self.person_back.push(previous);
                if self.person_back.len() > 100 {
                    self.person_back.remove(0);
                }
            }
        }
        self.history_current = next;
        self.person_forward.clear();
    }

    fn person_history_controls(&mut self, ui: &mut egui::Ui, editing: bool) {
        let back = self.person_back.last().map(|id| self.person_label(id));
        let forward = self.person_forward.last().map(|id| self.person_label(id));
        if tracked_control(
            ui.add_enabled(!editing && back.is_some(), egui::Button::new("Back")),
            "person-history:back",
        )
        .on_hover_text(
            back.map(|name| format!("Previous individual: {name}"))
                .unwrap_or_else(|| "No previous individual".into()),
        )
        .clicked()
        {
            self.step_person_history(false);
        }
        if tracked_control(
            ui.add_enabled(!editing && forward.is_some(), egui::Button::new("Forward")),
            "person-history:forward",
        )
        .on_hover_text(
            forward
                .map(|name| format!("Next individual: {name}"))
                .unwrap_or_else(|| "No next individual".into()),
        )
        .clicked()
        {
            self.step_person_history(true);
        }
    }

    fn step_person_history(&mut self, forward: bool) {
        let stack = if forward {
            &mut self.person_forward
        } else {
            &mut self.person_back
        };
        while let Some(target) = stack.pop() {
            if self.selected_person_id.as_ref() == Some(&target)
                || !self.people.iter().any(|person| person.id == target)
            {
                continue;
            }
            let opposite = if forward {
                &mut self.person_back
            } else {
                &mut self.person_forward
            };
            if let Some(current) = self.selected_person_id.clone() {
                if self.people.iter().any(|person| person.id == current)
                    && opposite.last() != Some(&current)
                {
                    opposite.push(current);
                    if opposite.len() > 100 {
                        opposite.remove(0);
                    }
                }
            }
            self.selected_person_id = Some(target.clone());
            self.history_current = Some(target);
            self.people_search.clear();
            self.tree_search.clear();
            self.confirm_delete_person = None;
            self.profile_jump = Some("overview");
            self.refresh_selected_person();
            return;
        }
    }

    fn refresh_selected_person(&mut self) {
        if let (Some(app), Some(pid)) = (&self.app, &self.selected_person_id) {
            self.person_events.clear();
            self.person_relationships.clear();
            match app.list_events_for_person(pid) {
                Ok(mut records) => {
                    crate::event_order::sort_events(&mut records);
                    self.person_events = records;
                }
                Err(e) => self.status_msg = format!("Cannot read events: {e}"),
            }
            match app.list_relationships_for_person(pid) {
                Ok(records) => self.person_relationships = records,
                Err(e) => self.status_msg = format!("Cannot read relationships: {e}"),
            }
        }
    }
}

// ── eframe::App ───────────────────────────────────────────────────────────────

impl eframe::App for KinforgeApp {
    fn ui(&mut self, root: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.render(root);
    }
    fn on_exit(&mut self, gl: Option<&eframe::glow::Context>) {
        if let Some(gl) = gl {
            spatial_mesh::release(gl);
        }
    }
}

impl KinforgeApp {
    fn render(&mut self, root: &mut egui::Ui) {
        let context = root.ctx().clone();
        let ctx = &context;
        // Show DB opener screen if no database is open
        if self.app.is_none() {
            egui::CentralPanel::default().show_inside(root, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(160.0);
                    ui.label(
                        egui::RichText::new("Kinforge Family History")
                            .size(30.0)
                            .color(egui::Color32::from_rgb(80, 140, 200)),
                    );
                    ui.add_space(8.0);
                    ui.label(
                        egui::RichText::new("Local-first genealogy software")
                            .color(desktop_style::tone(ui, [160, 171, 184], [73, 91, 108])),
                    );
                    ui.add_space(24.0);
                    ui.label("Database file:");
                    ui.add_sized(
                        [320.0, 24.0],
                        egui::TextEdit::singleline(&mut self.db_path_str),
                    );
                    ui.add_space(8.0);
                    ui.label("Open an existing family library, or enter a new .db filename in an existing local folder.");
                    ui.small("Creation never replaces an existing file. Opening an older library uses the protected migration process.");
                    ui.horizontal_wrapped(|ui| {
                        if tracked_control(ui.button("Open existing library"), "startup:open").clicked() {
                            self.open_db();
                        }
                        if tracked_control(ui.button("Create new empty library"), "startup:create").clicked() {
                            self.startup_library_action(false,true);
                        }
                    });
                    if !self.recent_libraries.is_empty() {
                        ui.collapsing("Recent local libraries", |ui| {
                            let mut selected = None;
                            egui::ScrollArea::vertical()
                                .max_height(120.0)
                                .show(ui, |ui| {
                                    for (index, path) in self.recent_libraries.iter().enumerate() {
                                        if tracked_control(
                                            ui.button(path.display().to_string()),
                                            &format!("recent:open:{index}"),
                                        )
                                        .clicked()
                                        {
                                            selected = Some(path.clone());
                                        }
                                    }
                                });
                            if let Some(path) = selected {
                                self.db_path_str = path.display().to_string();
                                self.open_db_mode(true);
                            }
                        });
                    }
                    if (!self.recent_libraries.is_empty() || self.recent_history_error.is_some())
                        && ui.button("Clear recent library list").clicked()
                    {
                        self.forget_recent_history();
                    }
                    if let Some(error) = &self.recent_history_error {
                        ui.label(error);
                    }
                    if let Some(err) = &self.open_error.clone() {
                        ui.add_space(8.0);
                        ui.colored_label(egui::Color32::RED, err);
                    }
                });
            });
            return;
        }

        if ctx.input(|i| i.viewport().close_requested()) {
            if self
                .selected_transfer
                .as_ref()
                .is_some_and(|transfer| transfer.busy())
            {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            } else {
                self.selected_transfer = None;
            }
        }
        if let Some(transfer) = self.selected_transfer.as_mut() {
            if let Some(app) = &self.app {
                if let Some(status) = transfer.show(root, app, &self.people, &self.recent_libraries)
                {
                    self.status_msg = status;
                    self.selected_transfer = None;
                }
                return;
            }
        }
        if self.place_merge_review.is_some() {
            if ctx.input(|i| i.viewport().close_requested()) {
                self.place_merge_review = None;
                self.place_merge_acknowledged = false;
            } else {
                self.tab_place_merge_review(root);
                return;
            }
        }
        if let Some(mut edit) = self.repository_record_edit.take() {
            if ctx.input(|i| i.viewport().close_requested()) {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.status_msg = "Finish or cancel the repository editor before closing.".into();
            }
            if !edit.show(
                root,
                self.app.as_ref().expect("open library"),
                &mut self.status_msg,
            ) {
                self.repository_record_edit = Some(edit);
            } else {
                self.repository_identity_filter = None;
                self.refresh_sources();
            }
            return;
        }
        if self.repository_addition.is_some() {
            if ctx.input(|i| i.viewport().close_requested()) {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.status_msg = "Finish or cancel the repository review before closing.".into();
            }
            self.tab_repository_addition(root);
            return;
        }
        if self.library_switch_barrier(root) {
            return;
        }
        self.library_switch_window(ctx);
        if self.library_switch.is_some() {
            ctx.request_repaint();
            return;
        }
        if self.automatic_backup(root) {
            return;
        }
        if self.backup_job.is_some() {
            egui::Panel::bottom("backup_progress").show_inside(root, |ui| {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Backup verification in progress — you may continue working.");
                    if let Some(started) = self.backup_started_at {
                        ui.small(format_elapsed_backup(started.elapsed()));
                    }
                });
            });
        }
        if let Some(error) = &self.backup_error {
            egui::Panel::bottom("backup_warning").show_inside(root,|ui|{
                ui.colored_label(egui::Color32::RED,error);
                ui.label("Database changes remain saved locally. Check the reported backup or restore error and retry.");
            });
        }

        // Do not navigate away while a form or a destructive confirmation is open.
        let editing = self.has_open_editor();
        if !editing && !ctx.egui_wants_keyboard_input() {
            let direction = ctx.input_mut(|input| {
                if input.consume_key(egui::Modifiers::CTRL, egui::Key::PageDown) {
                    Some(false)
                } else if input.consume_key(egui::Modifiers::CTRL, egui::Key::PageUp) {
                    Some(true)
                } else {
                    None
                }
            });
            if let Some(reverse) = direction {
                self.current_tab = self.current_tab.adjacent(reverse);
                self.immersive_workspace = false;
            }
        }

        self.observe_person_selection();
        if self.current_tab == Tab::People {
            egui::Panel::top("person_history_toolbar").show_inside(root, |ui| {
                ui.horizontal_wrapped(|ui| {
                    self.person_history_controls(ui, editing);
                    if let Some(id) = &self.selected_person_id {
                        ui.label(self.person_label(id));
                    }
                });
            });
        }

        let visual_workspace = matches!(self.current_tab, Tab::FamilyTree | Tab::Geography);
        if !visual_workspace
            || (self.immersive_workspace
                && !ctx.egui_wants_keyboard_input()
                && ctx.input(|i| i.key_pressed(egui::Key::Escape)))
        {
            self.immersive_workspace = false;
        }
        if visual_workspace {
            egui::Panel::top("visual_workspace_toolbar").show_inside(root, |ui| {
                ui.horizontal_wrapped(|ui| {
                    if self.current_tab == Tab::FamilyTree {
                        self.person_history_controls(ui, editing);
                        ui.separator();
                    }
                    if tracked_control(
                        ui.button(if self.immersive_workspace {
                            "Exit immersive view"
                        } else {
                            "Immersive view"
                        }),
                        "workspace:immersive",
                    )
                    .on_hover_text(
                        "Expand the visual workspace; Escape returns to normal navigation",
                    )
                    .clicked()
                    {
                        self.immersive_workspace = !self.immersive_workspace;
                    }
                    if self.immersive_workspace {
                        ui.strong(if self.current_tab == Tab::FamilyTree {
                            "Family studio"
                        } else {
                            "Geographic studio"
                        });
                        ui.small("Esc to restore navigation");
                    }
                });
            });
        }
        egui::Panel::bottom("workspace_status").show_inside(root, |ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(person_count_label(self.people.len())).small());
                ui.separator();
                ui.label(egui::RichText::new("Local library").small());
                if !self.status_msg.is_empty() {
                    ui.separator();
                    ui.label(egui::RichText::new(&self.status_msg).small());
                }
            });
        });
        if !self.immersive_workspace {
            egui::Panel::left("workspace_navigation")
                .resizable(false)
                .default_size(180.0)
                .show_inside(root, |ui| {
                    ui.add_space(5.0);
                    ui.horizontal(|ui| {
                        let (r, _) =
                            ui.allocate_exact_size(egui::vec2(28., 28.), egui::Sense::hover());
                        ui.painter()
                            .rect_filled(r, 7., egui::Color32::from_rgb(30, 79, 98));
                        desktop_style::navigation_symbol(
                            ui.painter(),
                            r.center(),
                            1,
                            egui::Color32::from_rgb(154, 229, 243),
                        );
                        ui.label(egui::RichText::new("Kinforge").size(21.).strong());
                    });
                    ui.label(egui::RichText::new("Family history").small())
                        .on_hover_text(
                        "Switch workspaces with Ctrl+Page Up / Ctrl+Page Down when not editing.",
                    );
                    ui.add_space(6.0);
                    let library = std::path::Path::new(&self.db_path_str)
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or("Research");
                    let switch_requested = ui
                        .horizontal(|ui| {
                            let requested = tracked_control(
                                ui.add_enabled(
                                    !editing && self.backup_job.is_none(),
                                    egui::Button::new("Switch"),
                                ),
                                "library:switch",
                            )
                            .on_hover_text("Switch to another local library")
                            .clicked();
                            ui.add(
                                egui::Label::new(egui::RichText::new(library).strong().color(
                                    desktop_style::tone(ui, [113, 198, 220], [24, 103, 128]),
                                ))
                                .truncate(),
                            )
                            .on_hover_text(&self.db_path_str);
                            requested
                        })
                        .inner;
                    if switch_requested {
                        self.library_dialog = true;
                        self.library_error = None;
                    }
                    ui.separator();
                    egui::ScrollArea::vertical()
                        .id_salt("navigation-scroll")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            let mut symbol = 0;
                            for &(group, tabs) in WORKSPACE_GROUPS {
                                ui.add_space(3.0);
                                ui.label(egui::RichText::new(group).size(10.0).strong().color(
                                    desktop_style::tone(ui, [151, 166, 185], [70, 88, 108]),
                                ));
                                for &(tab, label) in tabs {
                                    let active = self.current_tab == tab;
                                    let (rect, response) = ui.allocate_exact_size(
                                        egui::vec2(ui.available_width(), 28.0),
                                        egui::Sense::click(),
                                    );
                                    let painter = ui.painter();
                                    if active || response.hovered() {
                                        painter.rect_filled(
                                            rect,
                                            5.0,
                                            if active {
                                                desktop_style::tone(
                                                    ui,
                                                    [32, 81, 96],
                                                    [193, 225, 235],
                                                )
                                            } else {
                                                desktop_style::tone(
                                                    ui,
                                                    [39, 49, 61],
                                                    [224, 234, 242],
                                                )
                                            },
                                        );
                                    }
                                    if active {
                                        painter.rect_filled(
                                            egui::Rect::from_min_size(
                                                rect.min + egui::vec2(0., 4.),
                                                egui::vec2(3., rect.height() - 8.),
                                            ),
                                            2.0,
                                            desktop_style::tone(
                                                ui,
                                                [113, 198, 220],
                                                [24, 103, 128],
                                            ),
                                        );
                                    }
                                    desktop_style::navigation_symbol(
                                        painter,
                                        rect.left_center() + egui::vec2(16., 0.),
                                        symbol,
                                        if active {
                                            desktop_style::tone(ui, [154, 229, 243], [20, 95, 120])
                                        } else {
                                            desktop_style::tone(ui, [152, 175, 196], [62, 91, 113])
                                        },
                                    );
                                    symbol += 1;
                                    painter.text(
                                        rect.left_center() + egui::vec2(30., 0.),
                                        egui::Align2::LEFT_CENTER,
                                        label,
                                        egui::FontId::proportional(13.0),
                                        if active {
                                            desktop_style::tone(ui, [255, 255, 255], [15, 49, 66])
                                        } else {
                                            desktop_style::tone(ui, [200, 214, 226], [33, 53, 70])
                                        },
                                    );
                                    response.widget_info(|| {
                                        egui::WidgetInfo::selected(
                                            egui::WidgetType::SelectableLabel,
                                            ui.is_enabled(),
                                            active,
                                            label,
                                        )
                                    });
                                    if response.has_focus() {
                                        painter.rect_stroke(
                                            rect,
                                            5.,
                                            egui::Stroke::new(
                                                2_f32,
                                                desktop_style::focus_color(ui.visuals().dark_mode),
                                            ),
                                            egui::StrokeKind::Inside,
                                        );
                                    }
                                    if response.clicked() {
                                        response.request_focus();
                                        self.current_tab = tab;
                                    }
                                    #[cfg(test)]
                                    ACTION_RECTS.with(|r| {
                                        r.borrow_mut()
                                            .insert(format!("tab:{tab:?}"), response.rect);
                                    });
                                }
                            }
                        });
                });
        }
        if self.current_tab != Tab::Research {
            self.dashboard.invalidate();
        }
        if self.current_tab != Tab::FamilyTree {
            self.family_tree.invalidate_portraits();
        }
        if self.current_tab != Tab::People {
            self.portrait.invalidate();
            self.profile_research.invalidate();
        }
        match self.current_tab {
            Tab::People => self.tab_people(root),
            Tab::FamilyTree => self.tab_family_tree(root),
            Tab::Research => self.tab_research_dashboard(root),
            Tab::Geography => self.tab_geography(root),
            Tab::Sources => self.tab_sources(root),
            Tab::Media => {
                if let Some(parent) = std::path::Path::new(&self.db_path_str).parent() {
                    self.media_library
                        .review_directory(parent.join("archive-review"));
                }
                self.media_library
                    .show(root, self.app.as_ref(), &mut self.status_msg);
            }
            Tab::Places => self.tab_places(root),
            Tab::Tasks => self.tab_tasks(root),
            Tab::Evidence => self.tab_evidence(root),
            Tab::Reports => self.tab_reports(root),
            Tab::ImportExport => self.tab_import_export(root),
            Tab::Settings => self.tab_settings(root),
        }
        self.evidence_windows(ctx);
        self.proof_workspace.show(ctx, self.app.as_ref());
        self.media_library
            .windows(ctx, self.app.as_ref(), &mut self.status_msg);
        if let Some(claim) = self.media_library.take_requested_claim() {
            if self.claim_edit.is_some() {
                self.status_msg = "Finish or cancel the open assertion editor first.".into();
            } else {
                self.claim_edit = Some((Some(claim.clone()), claim));
            }
        }
        if let Some(draft) = self.media_library.take_requested_new_claim() {
            if self.claim_edit.is_some() {
                self.status_msg = "Finish or cancel the open assertion editor first.".into();
            } else {
                self.claim_edit = Some((None, draft));
            }
        }
        self.relationship_windows(ctx);
        self.merge_window(ctx);
        self.backup_settings_window(ctx);
        self.claim_window(ctx);
        self.place_window(ctx);
        self.backup_failure_window(ctx);
    }
}

// ── People tab ────────────────────────────────────────────────────────────────

impl KinforgeApp {
    fn start_backup_job(&mut self, work: BackupWork) -> Result<(), String> {
        if self.backup_job.is_some() {
            return Err("A backup or restore is already running".into());
        }
        let job = std::thread::Builder::new()
            .name("kinforge-backup".into())
            .spawn(move || work.execute())
            .map_err(|e| e.to_string())?;
        self.backup_started_at = Some(std::time::Instant::now());
        self.backup_job = Some(job);
        self.backup_status = "Backup or restore running…".into();
        Ok(())
    }

    fn queue_ordinary_backup(&mut self, force: bool) -> Result<bool, String> {
        if self.backup_job.is_some() {
            return Err("A backup or restore is already running".into());
        }
        let Some(app) = &self.app else {
            return Ok(false);
        };
        let request = app.prepare_backup(force).map_err(|e| e.to_string())?;
        if let Some(request) = request {
            self.start_backup_job(BackupWork::Ordinary(request))?;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    fn finish_backup_job(&mut self) -> Option<Result<(), String>> {
        if !self
            .backup_job
            .as_ref()
            .is_some_and(|job| job.is_finished())
        {
            return None;
        }
        let job = self.backup_job.take().expect("finished job");
        self.backup_started_at = None;
        let settings = std::mem::take(&mut self.settings_saving);
        let result = match job.join() {
            Ok(Ok(BackupOutcome::Settings(policy))) => {
                let app = self
                    .app
                    .as_mut()
                    .expect("database open during settings worker");
                let force = app.apply_backup_policy(&policy);
                self.backup_on_open_pending =
                    force || (self.backup_on_open_pending && policy.backup_on_open);
                self.backup_settings = None;
                self.backup_status = "Backup settings saved and active.".into();
                if force {
                    self.backup_status
                        .push_str(" A fresh verified backup is queued.");
                }
                Ok(())
            }
            Ok(Ok(BackupOutcome::Ordinary(receipt))) => self
                .app
                .as_ref()
                .ok_or_else(|| "Database closed during backup".to_string())
                .and_then(|app| app.accept_backup(receipt).map_err(|e| e.to_string()))
                .map(|path| {
                    self.backup_source = path.display().to_string();
                    self.backup_status = format!("Verified backup: {}", path.display());
                    self.backup_error = None;
                }),
            Ok(Ok(BackupOutcome::Copy(path))) => {
                self.backup_status = format!("Verified backup: {}", path.display());
                Ok(())
            }
            Ok(Ok(BackupOutcome::Restore(path))) => {
                self.backup_status = format!("Verified restore: {}", path.display());
                Ok(())
            }
            Ok(Err(e)) => Err(e),
            Err(_) => Err(
                "Backup worker terminated unexpectedly; no successful backup acknowledged".into(),
            ),
        };
        if let Err(e) = &result {
            if settings {
                if let Some(editor) = &mut self.backup_settings {
                    editor.error = Some(e.clone());
                }
                self.backup_status = format!("Settings not saved: {e}");
                // A failed settings edit does not acknowledge any backup.
                // The old policy remains active and governs shutdown.
                return Some(Ok(()));
            }
            self.backup_error = Some(format!("Backup or restore failed: {e}"));
            self.backup_status = e.clone();
        }
        Some(result)
    }

    /// Returns true when normal editing must be suppressed during shutdown.
    fn automatic_backup(&mut self, root: &mut egui::Ui) -> bool {
        let context = root.ctx().clone();
        let ctx = &context;
        let now = std::time::Instant::now();
        let Some(app) = &self.app else {
            return false;
        };
        let on_close = app.config.backup_on_close;
        let close = ctx.input(|i| i.viewport().close_requested());
        if close && self.close_without_backup {
            return true;
        }
        if close {
            if self.backup_job.is_some() || on_close || self.backup_on_open_pending {
                self.closing_for_backup = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            } else {
                return true;
            }
        }
        let completed = self.finish_backup_job();
        let app = self.app.as_ref().expect("database open");
        let minutes = app.config.automatic_backup_minutes;
        let on_close = app.config.backup_on_close;
        if let Some(result) = completed {
            self.backup_next_check = now
                + std::time::Duration::from_secs(if result.is_ok() {
                    u64::from(minutes.max(1)) * 60
                } else {
                    60
                });
            if result.is_err() && self.closing_for_backup {
                self.backup_close_prompt = true;
            }
        }
        if self.backup_job.is_none() && !self.backup_close_prompt {
            let due = self.backup_on_open_pending || (minutes > 0 && now >= self.backup_next_check);
            if due || (self.closing_for_backup && on_close) {
                let force = self.backup_on_open_pending;
                self.backup_on_open_pending = false;
                match self.queue_ordinary_backup(force) {
                    Ok(true) => {}
                    Ok(false) => {
                        self.backup_next_check =
                            now + std::time::Duration::from_secs(u64::from(minutes.max(1)) * 60);
                    }
                    Err(e) => {
                        self.backup_error = Some(format!("Backup could not start: {e}"));
                        self.backup_next_check = now + std::time::Duration::from_secs(60);
                        if self.closing_for_backup {
                            self.backup_close_prompt = true;
                        }
                    }
                }
            }
            if self.closing_for_backup && self.backup_job.is_none() && !self.backup_close_prompt {
                // No local edits are allowed during the close barrier. The
                // captured token is rechecked after every completed copy.
                self.close_without_backup = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
        if self.backup_job.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        } else if minutes > 0 {
            ctx.request_repaint_after(self.backup_next_check.saturating_duration_since(now));
        }
        if self.closing_for_backup {
            egui::CentralPanel::default().show_inside(root, |ui| {
                ui.heading("Closing Kinforge");
                if self.backup_job.is_some() {
                    ui.spinner();
                    ui.label("Waiting for verified backup or restore to finish.");
                    if let Some(started) = self.backup_started_at {
                        ui.label(format_elapsed_backup(started.elapsed()));
                    }
                    ui.small("Independent network backups can take longer. Kinforge will close after verification succeeds.");
                }
                if self.backup_job.is_some() && ui.button("Keep working").clicked() {
                    self.closing_for_backup = false;
                    self.backup_close_prompt = false;
                }
            });
            self.backup_failure_window(ctx);
            return true;
        }
        false
    }

    fn backup_failure_window(&mut self, ctx: &egui::Context) {
        if !self.backup_close_prompt {
            return;
        }
        let mut stay = false;
        let mut retry = false;
        let mut exit = false;
        egui::Window::new("Backup failed — review before closing").collapsible(false).show(ctx,|ui|{
            ui.label(self.backup_error.as_deref().unwrap_or("Backup failed"));
            ui.label("Your committed records are still in the local database. The latest independent backup may be incomplete.");
            if tracked_action(ui,"Retry backup").clicked(){retry=true;}
            if ui.button("Keep working").clicked(){stay=true;}
            if tracked_action(ui,"Close without a new backup").clicked(){exit=true;}
        });
        if stay {
            self.backup_close_prompt = false;
            self.closing_for_backup = false;
        }
        if retry {
            self.backup_close_prompt = false;
            self.backup_on_open_pending = true;
        }
        if exit {
            self.close_without_backup = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    fn person_label(&self, id: &PersonId) -> String {
        self.people
            .iter()
            .find(|p| &p.id == id)
            .map(|p| p.display_name())
            .unwrap_or_else(|| id.to_string())
    }

    fn relationship_windows(&mut self, ctx: &egui::Context) {
        if let Some((original, mut draft)) = self.edit_relationship.take() {
            let mut open = true;
            let mut save = false;
            let mut cancel = false;
            egui::Window::new("Edit relationship")
                .default_width(420.)
                .open(&mut open)
                .show(ctx, |ui| {
                    egui::ComboBox::from_id_salt("edit_rel_type")
                        .selected_text(draft.rel_type.to_string())
                        .show_ui(ui, |ui| {
                            for kind in [
                                RelationshipType::ParentChild,
                                RelationshipType::Spouse,
                                RelationshipType::Sibling,
                                RelationshipType::AdoptiveParent,
                                RelationshipType::Godparent,
                                RelationshipType::HalfSibling,
                                RelationshipType::StepParent,
                                RelationshipType::Foster,
                            ] {
                                ui.selectable_value(
                                    &mut draft.rel_type,
                                    kind.clone(),
                                    kind.to_string(),
                                );
                            }
                        });
                    ui.label("First person (parent for parent-type relationships)");
                    relationship_endpoint_picker(
                        ui,
                        "rel_first",
                        &self.people,
                        &mut self.edit_rel_search[0],
                        &mut draft.person1_id,
                        &draft.person2_id,
                    );
                    ui.label("Second person (child for parent-type relationships)");
                    relationship_endpoint_picker(
                        ui,
                        "rel_second",
                        &self.people,
                        &mut self.edit_rel_search[1],
                        &mut draft.person2_id,
                        &draft.person1_id,
                    );
                    egui::ScrollArea::vertical()
                        .id_salt("relationship-notes")
                        .max_height(120.)
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            edit_optional(
                                ui,
                                "Relationship evidence notes",
                                &mut draft.notes,
                                true,
                            );
                        });
                    ui.horizontal(|ui| {
                        let valid = draft.person1_id != draft.person2_id
                            && self.people.iter().any(|p| p.id == draft.person1_id)
                            && self.people.iter().any(|p| p.id == draft.person2_id);
                        save = tracked_control(
                            ui.add_enabled(valid, egui::Button::new("Save relationship")),
                            "Save relationship",
                        )
                        .clicked();
                        cancel = ui.button("Cancel").clicked();
                    });
                });
            if save {
                match self
                    .app
                    .as_ref()
                    .map(|a| a.update_relationship_checked(&original, draft.clone()))
                {
                    Some(Ok(_)) => {
                        self.refresh_selected_person();
                        self.status_msg = "Relationship saved.".into();
                    }
                    Some(Err(e)) => {
                        self.status_msg = e.to_string();
                        self.edit_relationship = Some((original, draft));
                    }
                    None => {}
                }
            } else if open && !cancel {
                self.edit_relationship = Some((original, draft));
            }
        }
        if let Some(rel) = self.delete_relationship.take() {
            let mut open = true;
            let mut delete = false;
            let mut cancel = false;
            egui::Window::new("Remove relationship?").open(&mut open).show(ctx,|ui|{
                ui.label(format!("{} — {} — {}",self.person_label(&rel.person1_id),rel.rel_type,self.person_label(&rel.person2_id)));
                ui.label("A verified recovery snapshot is required. People and their other records are retained.");
                ui.horizontal(|ui|{delete=tracked_action(ui,"Confirm removal").clicked();cancel=ui.button("Cancel").clicked();});
            });
            if delete {
                match self
                    .app
                    .as_ref()
                    .map(|a| a.delete_relationship_checked(&rel))
                {
                    Some(Ok(())) => {
                        self.refresh_selected_person();
                        self.status_msg = "Relationship removed.".into();
                    }
                    Some(Err(e)) => {
                        self.status_msg = e.to_string();
                    }
                    None => {}
                }
            } else if open && !cancel {
                self.delete_relationship = Some(rel);
            }
        }
    }

    fn edit_windows(&mut self, ctx: &egui::Context) {
        if let Some((original, mut draft)) = self.edit_person.take() {
            let mut open = true;
            let mut save = false;
            let mut cancel = false;
            egui::Window::new("Edit Person")
                .open(&mut open)
                .resizable(true)
                .show(ctx, |ui| {
                    ui.label(format!(
                        "Editing {} ({})",
                        original.display_name(),
                        original.id
                    ));
                    egui::ComboBox::from_id_salt("edit_person_sex")
                        .selected_text(draft.sex.to_string())
                        .show_ui(ui, |ui| {
                            for sex in [Sex::Unknown, Sex::Male, Sex::Female] {
                                ui.selectable_value(&mut draft.sex, sex.clone(), sex.to_string());
                            }
                        });
                    egui::ScrollArea::vertical()
                        .max_height(350.0)
                        .show(ui, |ui| {
                            let mut remove = None;
                            for (i, name) in draft.names.iter_mut().enumerate() {
                                ui.push_id(i, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.label(format!("Name {}", i + 1));
                                        if ui.button("Remove name").clicked() {
                                            remove = Some(i);
                                        }
                                    });
                                    edit_optional(ui, "Given", &mut name.given, false);
                                    edit_optional(ui, "Surname", &mut name.surname, false);
                                    edit_optional(ui, "Prefix", &mut name.prefix, false);
                                    edit_optional(ui, "Suffix", &mut name.suffix, false);
                                    egui::ComboBox::from_id_salt("name_type")
                                        .selected_text(name.name_type.to_string())
                                        .show_ui(ui, |ui| {
                                            for kind in [
                                                NameType::Birth,
                                                NameType::Married,
                                                NameType::AlsoKnownAs,
                                                NameType::Nickname,
                                                NameType::Other,
                                            ] {
                                                ui.selectable_value(
                                                    &mut name.name_type,
                                                    kind.clone(),
                                                    kind.to_string(),
                                                );
                                            }
                                        });
                                    ui.separator();
                                });
                            }
                            if let Some(i) = remove {
                                draft.names.remove(i);
                            }
                            if ui.button("Add name variant").clicked() {
                                draft.names.push(PersonName {
                                    given: None,
                                    surname: None,
                                    prefix: None,
                                    suffix: None,
                                    name_type: NameType::Other,
                                });
                            }
                        });
                    edit_optional(ui, "Research notes", &mut draft.notes, true);
                    ui.horizontal(|ui| {
                        save = tracked_action(ui, "Save changes").clicked();
                        cancel = tracked_action(ui, "Cancel").clicked();
                    });
                });
            if save {
                let result = self
                    .app
                    .as_ref()
                    .map(|app| app.update_person_checked(&original, draft.clone()));
                match result {
                    Some(Ok(_)) => {
                        self.status_msg = "Person saved.".into();
                        self.refresh_people();
                        self.refresh_selected_person();
                    }
                    Some(Err(e)) => {
                        self.status_msg = e.to_string();
                        self.edit_person = Some((original, draft));
                    }
                    None => {}
                }
            } else if open && !cancel {
                self.edit_person = Some((original, draft));
            }
        }
        if let Some(mut edit) = self.edit_event.take() {
            let mut open = true;
            let mut save = false;
            let mut cancel = false;
            egui::Window::new("Edit Event")
                .open(&mut open)
                .show(ctx, |ui| {
                    ui.label(format!(
                        "For: {}",
                        self.person_label(&edit.original.person_id)
                    ));
                    ui.label("Event type");
                    ui.text_edit_singleline(&mut edit.event_type_text);
                    ui.label("Date / original date expression");
                    ui.text_edit_singleline(&mut edit.date_text);
                    if let Some(app) = &self.app {
                        match app.list_places() {
                            Ok(places) => {
                                let label = places
                                    .iter()
                                    .find(|p| Some(&p.id) == edit.draft.place_id.as_ref())
                                    .map(|p| p.name.clone())
                                    .unwrap_or_else(|| "No place".into());
                                egui::ComboBox::from_id_salt("edit_event_place")
                                    .selected_text(label)
                                    .show_ui(ui, |ui| {
                                        ui.selectable_value(
                                            &mut edit.draft.place_id,
                                            None,
                                            "No place",
                                        );
                                        for place in places {
                                            ui.selectable_value(
                                                &mut edit.draft.place_id,
                                                Some(place.id.clone()),
                                                format!("{} ({})", place.name, place.id),
                                            );
                                        }
                                    });
                            }
                            Err(e) => {
                                ui.colored_label(egui::Color32::RED, e.to_string());
                            }
                        }
                    }
                    edit_optional(
                        ui,
                        "Event description / attribute value",
                        &mut edit.draft.description,
                        true,
                    );
                    edit_optional(ui, "Notes", &mut edit.draft.notes, true);
                    ui.horizontal(|ui| {
                        save = tracked_action(ui, "Save changes").clicked();
                        cancel = tracked_action(ui, "Cancel").clicked();
                    });
                });
            if save {
                let result = self
                    .app
                    .as_ref()
                    .map(|app| app.update_event_checked(&edit.original, edit.updated()));
                match result {
                    Some(Ok(_)) => {
                        self.status_msg = "Event saved.".into();
                        self.refresh_selected_person();
                    }
                    Some(Err(e)) => {
                        self.status_msg = e.to_string();
                        self.edit_event = Some(edit);
                    }
                    None => {}
                }
            } else if open && !cancel {
                self.edit_event = Some(edit);
            }
        }
    }

    fn navigate_fulltext(&mut self, action: fulltext_workspace::Action) {
        use fulltext_workspace::Action;
        self.fulltext.error = None;
        match action {
            Action::Person(id) => {
                self.people_search.clear();
                self.selected_person_id = Some(id);
                self.confirm_delete_person = None;
                self.refresh_selected_person();
                self.current_tab = Tab::People;
            }
            Action::Event(event) if self.edit_event.is_none() => {
                self.people_search.clear();
                self.selected_person_id = Some(event.person_id.clone());
                self.confirm_delete_person = None;
                self.refresh_selected_person();
                self.edit_event = Some(EventEdit::new(event));
                self.current_tab = Tab::People;
            }
            Action::Event(_) => {
                self.fulltext.error = Some(
                    "Finish or cancel the open event editor before opening another event.".into(),
                );
            }
            Action::Source(id) if self.source_edit.is_none() => {
                self.sources_search.clear();
                self.selected_source = Some(id);
                self.current_tab = Tab::Sources;
            }
            Action::Source(_) => {
                self.fulltext.error = Some(
                    "Finish or cancel the open source editor before opening another source.".into(),
                );
            }
            Action::Place(place) if self.place_edit.is_none() => {
                self.place_edit = Some(PlaceEdit::new(Some(place)));
                self.current_tab = Tab::Places;
            }
            Action::Place(_) => {
                self.fulltext.error = Some(
                    "Finish or cancel the open place editor before opening another place.".into(),
                );
            }
        }
    }

    fn navigate_problem(&mut self, action: problem_workspace::Action) {
        use problem_workspace::Action;
        if self.has_open_editor() {
            self.problems.error =
                Some("Finish or cancel the open editor before reviewing another record.".into());
            return;
        }
        let Some(app) = &self.app else {
            return;
        };
        let result = match action {
            Action::Person(id) => app.get_person(&id).map(|person| (person.id, None, None)),
            Action::Event(id) => app
                .get_event(&id)
                .map(|event| (event.person_id.clone(), Some(event), None)),
            Action::Relationship(id) => app
                .get_relationship(&id)
                .map(|rel| (rel.person1_id.clone(), None, Some(rel))),
        };
        let (person, event, relationship) = match result {
            Ok(records) => records,
            Err(error) => {
                self.problems.error = Some(format!(
                    "Record no longer available: {error}. Refresh the review."
                ));
                return;
            }
        };
        self.problems.error = None;
        self.people_search.clear();
        self.people_directory = people_directory::Directory::default();
        self.person_groups.clear_filter();
        self.selected_person_id = Some(person);
        self.profile_jump = Some(if relationship.is_some() {
            "family"
        } else if event.is_some() {
            "facts"
        } else {
            "overview"
        });
        self.refresh_selected_person();
        self.current_tab = Tab::People;
        if let Some(event) = event {
            self.edit_event = Some(EventEdit::new(event));
        }
        if let Some(rel) = relationship {
            self.edit_rel_search = Default::default();
            self.edit_relationship = Some((rel.clone(), rel));
        }
    }

    fn tab_research_dashboard(&mut self, root: &mut egui::Ui) {
        egui::CentralPanel::default().show_inside(root, |ui| {
            let editing = self.has_open_editor();
            let Some(app) = self.app.as_ref() else {
                return;
            };
            ui.horizontal_wrapped(|ui| {
                if ui
                    .selectable_label(
                        !self.show_fulltext && !self.show_problems,
                        "Research overview",
                    )
                    .clicked()
                {
                    self.show_fulltext = false;
                    self.show_problems = false;
                }
                if tracked_control(
                    ui.selectable_label(self.show_fulltext, "Library text search"),
                    "library-search",
                )
                .clicked()
                {
                    self.show_fulltext = true;
                    self.show_problems = false;
                }
                if tracked_control(
                    ui.selectable_label(self.show_problems, "Family problems"),
                    "research:problems",
                )
                .clicked()
                {
                    self.show_problems = true;
                    self.show_fulltext = false;
                }
            });
            ui.separator();
            if self.show_problems {
                if let Some(action) = self.problems.show(ui, app, &self.people, editing) {
                    self.navigate_problem(action);
                }
                return;
            }
            if self.show_fulltext {
                if let Some(action) = self.fulltext.show(ui, app) {
                    self.navigate_fulltext(action);
                }
                return;
            }
            match self.dashboard.show(ui, app) {
                Some(research_dashboard::Action::Person(id)) => {
                    self.selected_person_id = Some(id);
                    self.confirm_delete_person = None;
                    self.refresh_selected_person();
                    self.current_tab = Tab::People;
                }
                Some(research_dashboard::Action::Claim(c)) => {
                    if self.claim_edit.is_none() {
                        self.claim_edit = Some((Some(c.clone()), c));
                        self.current_tab = Tab::Evidence;
                    }
                }
                Some(research_dashboard::Action::Task(t)) if self.task_edit.is_none() => {
                    self.task_edit = Some((Some(t.clone()), t));
                    self.current_tab = Tab::Tasks;
                }
                _ => {}
            }
        });
    }

    fn tab_geography(&mut self, root: &mut egui::Ui) {
        if let Some(parent) = std::path::Path::new(&self.db_path_str).parent() {
            self.geography
                .configure_references(parent.join("location-references.tsv"));
        }
        egui::CentralPanel::default().show_inside(root, |ui| {
            let Some(app) = self.app.as_ref() else {
                return;
            };
            match self
                .geography
                .show(ui, app, self.selected_person_id.as_ref())
            {
                Some(geography::Action::Edit(place)) if self.place_edit.is_none() => {
                    self.place_edit = Some(PlaceEdit::new(Some(place)));
                    self.current_tab = Tab::Places;
                }
                Some(geography::Action::Person(id)) => {
                    self.selected_person_id = Some(id);
                    self.confirm_delete_person = None;
                    self.refresh_selected_person();
                    self.current_tab = Tab::People;
                }
                Some(geography::Action::Citations(id)) => {
                    self.citation_event = Some(id);
                }
                _ => {}
            }
        });
    }

    fn has_open_editor(&self) -> bool {
        self.selected_transfer.is_some()
            || self.place_merge_review.is_some()
            || self.repository_addition.is_some()
            || self.repository_record_edit.is_some()
            || self.place_jurisdiction_editor.has_draft()
            || self.locality_editor.has_draft()
            || self.geography.has_jurisdiction_draft()
            || self.confirm_delete_person.is_some()
            || self.merge_dialog.is_some()
            || self.edit_person.is_some()
            || self.edit_event.is_some()
            || self.edit_relationship.is_some()
            || self.delete_relationship.is_some()
            || self.show_add_person
            || self.show_add_event
            || self.show_add_relationship
            || self.place_edit.is_some()
            || self.source_edit.is_some()
            || self.citation_event.is_some()
            || self.citation_edit.is_some()
            || self.original_import.is_some()
            || self.original_export.is_some()
            || self.task_edit.is_some()
            || self.claim_edit.is_some()
            || self.backup_settings.is_some()
            || self.backup_close_prompt
            || self.media_library.blocks_workspace_shortcuts()
            || self.proof_workspace.blocks_workspace_shortcuts()
    }

    fn begin_relative_entry(&mut self, anchor: PersonId) {
        if self.has_open_editor() {
            return;
        }
        self.person_form = PersonForm {
            relative_to: Some(anchor.clone()),
            sex: "Unknown".into(),
            ..Default::default()
        };
        self.show_add_person = true;
        self.selected_person_id = Some(anchor);
        self.confirm_delete_person = None;
        self.profile_jump = Some("overview");
        self.refresh_selected_person();
        self.current_tab = Tab::People;
        self.immersive_workspace = false;
    }

    fn begin_existing_relative_entry(&mut self, anchor: PersonId) {
        if self.has_open_editor() {
            return;
        }
        self.relationship_owner = Some(anchor.clone());
        self.rel_person2_id_str.clear();
        self.relationship_search.clear();
        self.rel_notes.clear();
        self.rel_type_str.clear();
        self.rel_reverse = false;
        self.show_add_relationship = true;
        self.selected_person_id = Some(anchor);
        self.profile_jump = Some("overview");
        self.refresh_selected_person();
        self.current_tab = Tab::People;
        self.immersive_workspace = false;
    }

    fn selected_relative_kind(&self) -> Option<RelativeKind> {
        RelativeKind::ALL.into_iter().find(|kind| {
            let (relation, relative_first) = kind.relationship();
            relation.to_string() == self.rel_type_str
                && (relative_first == self.rel_reverse
                    || matches!(
                        relation,
                        RelationshipType::Spouse
                            | RelationshipType::Sibling
                            | RelationshipType::HalfSibling
                    ))
        })
    }

    fn tab_family_tree(&mut self, root: &mut egui::Ui) {
        let mut chosen = self
            .selected_person_id
            .clone()
            .filter(|id| self.people.iter().any(|p| p.id == *id));
        if chosen.is_none() {
            chosen = self.people.first().map(|p| p.id.clone());
        }
        // The inspector stays connected to the focal person rather than creating a second selection.
        if !self.immersive_workspace && root.available_width() >= 900.0 {
            egui::Panel::right("tree_inspector")
                .resizable(true)
                .default_size(244.0)
                .min_size(200.0)
                .show_inside(root, |ui| {
                    ui.heading("Individual");
                    if let Some(id) = chosen.clone() {
                        if let Some(p) = self.people.iter().find(|p| p.id == id) {
                            ui.label(egui::RichText::new(p.display_name()).size(19.0).strong());
                            if tracked_action(ui, "Open individual profile").clicked() {
                                self.current_tab = Tab::People;
                            }
                            if self.selected_person_id.as_ref() == Some(&id) {
                                ui.separator();
                                ui.strong("Vital records");
                                for event in self.person_events.iter().filter(|e| {
                                    matches!(
                                        e.event_type,
                                        EventType::Birth | EventType::Death | EventType::Marriage
                                    )
                                }) {
                                    ui.label(format!(
                                        "{}: {}",
                                        event.event_type,
                                        event
                                            .date
                                            .as_ref()
                                            .map(ToString::to_string)
                                            .unwrap_or_else(|| "Undated".into())
                                    ));
                                }
                                if self.person_events.is_empty() {
                                    ui.label("No recorded events");
                                }
                                ui.separator();
                                ui.strong("Family connections");
                                egui::ScrollArea::vertical()
                                    .max_height(240.0)
                                    .show(ui, |ui| {
                                        for relationship in &self.person_relationships {
                                            let other = if relationship.person1_id == id {
                                                &relationship.person2_id
                                            } else {
                                                &relationship.person1_id
                                            };
                                            ui.label(
                                                egui::RichText::new(relationship_label(
                                                    relationship,
                                                    &id,
                                                ))
                                                .small(),
                                            );
                                            if ui
                                                .link(self.person_label(other))
                                                .on_hover_text(
                                                    relationship
                                                        .notes
                                                        .as_deref()
                                                        .unwrap_or("Recorded relationship"),
                                                )
                                                .clicked()
                                            {
                                                self.selected_person_id = Some(other.clone());
                                            }
                                        }
                                    });
                                if self.selected_person_id.as_ref() != Some(&id) {
                                    chosen = self.selected_person_id.clone();
                                    self.confirm_delete_person = None;
                                    self.refresh_selected_person();
                                }
                            }
                            ui.separator();
                            if tracked_action(ui, "Evidence and assertions").clicked() {
                                self.claim_person_only = true;
                                self.claim_filter.clear();
                                self.current_tab = Tab::Evidence;
                            }
                            if ui.button("Research tasks").clicked() {
                                self.task_person_only = true;
                                self.current_tab = Tab::Tasks;
                            }
                            if ui.button("Linked documents").clicked() {
                                if let Some(id) = chosen.as_ref() {
                                    self.media_library
                                        .scope(MediaEntityType::Person, id.as_str());
                                    self.current_tab = Tab::Media;
                                }
                            }
                        }
                    }
                });
        }
        egui::CentralPanel::default().show_inside(root, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label("Focus individual");
                ui.add(
                    egui::TextEdit::singleline(&mut self.tree_search)
                        .hint_text("Search names")
                        .desired_width(180.0),
                );
                let filter = kinforge_core::models::RecordedNameSearch::new(&self.tree_search);
                let title = chosen
                    .as_ref()
                    .and_then(|id| self.people.iter().find(|p| p.id == *id))
                    .map(Person::display_name)
                    .unwrap_or_else(|| "No individuals".into());
                egui::ComboBox::from_id_salt("tree_focal")
                    .selected_text(title)
                    .show_ui(ui, |ui| {
                        for p in &self.people {
                            if filter.is_empty() || p.names.iter().any(|n| filter.matches(n)) {
                                ui.selectable_value(
                                    &mut chosen,
                                    Some(p.id.clone()),
                                    p.display_name(),
                                );
                            }
                        }
                    });
                if tracked_control(
                    ui.add_enabled(
                        chosen.is_some() && !self.has_open_editor(),
                        egui::Button::new("Add relative"),
                    ),
                    "tree:add-relative",
                )
                .clicked()
                {
                    if let Some(id) = chosen.clone() {
                        self.begin_relative_entry(id);
                    }
                }
                if tracked_control(
                    ui.add_enabled(
                        chosen.is_some() && !self.has_open_editor(),
                        egui::Button::new("Link existing relative"),
                    ),
                    "tree:link-relative",
                )
                .clicked()
                {
                    if let Some(id) = chosen.clone() {
                        self.begin_existing_relative_entry(id);
                    }
                }
            });
            let Some(id) = chosen.clone() else {
                ui.label("Add people and relationships to begin your family tree.");
                return;
            };
            let Some(app) = self.app.as_ref() else {
                return;
            };
            let db = app.database();
            match db.atomic(|| Ok((db.list_all_relationships()?, db.list_all_events()?))) {
                Ok((relationships, events)) => {
                    if let Some(action) = self.family_tree.show(
                        ui,
                        &self.people,
                        &relationships,
                        &events,
                        &id,
                        Some(app),
                    ) {
                        match action {
                            family_tree::Action::Focus(id) => chosen = Some(id),
                            family_tree::Action::Profile(id) => {
                                chosen = Some(id);
                                self.current_tab = Tab::People;
                            }
                        }
                    }
                }
                Err(e) => {
                    ui.colored_label(
                        egui::Color32::RED,
                        format!("Cannot read relationships: {e}"),
                    );
                }
            }
        });
        if self.selected_person_id != chosen {
            self.selected_person_id = chosen;
            self.confirm_delete_person = None;
            self.refresh_selected_person();
        }
    }

    fn tab_people(&mut self, root: &mut egui::Ui) {
        let context = root.ctx().clone();
        let ctx = &context;
        egui::Panel::left("people_list")
            .resizable(true)
            .default_size(210.0)
            .min_size(180.0)
            .show_inside(root, |ui| {
                ui.heading("People");
                ui.horizontal(|ui| {
                    ui.label("🔍");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.people_search)
                            .hint_text("Name or person ID")
                            .desired_width(f32::INFINITY),
                    );
                });
                ui.add_space(4.0);
                if tracked_action(ui, "➕  Add Person").clicked() && !self.show_add_person {
                    self.show_add_person = true;
                    self.person_form = PersonForm::default();
                }
                ui.separator();

                let editing = self.has_open_editor();
                if tracked_control(ui.add_enabled(!editing && !self.library_dialog && self.backup_job.is_none() && !self.closing_for_backup,
                    egui::Button::new("Copy selected people")), "people:copy-selected").clicked() {
                    self.selected_transfer = Some(selected_transfer::Workspace::new(self.selected_person_id.as_ref()));
                    ctx.request_repaint();
                }
                if let Some(app) = &self.app {
                    let selected = self
                        .selected_person_id
                        .as_ref()
                        .and_then(|id| self.people.iter().find(|p| &p.id == id));
                    self.person_groups
                        .bookmark_controls(ui, app, selected, editing);
                    self.person_groups
                        .controls(ui, app, self.selected_person_id.as_ref(), editing);
                }
                self.people_directory.controls(ui, &mut self.people_search);
                if (self.people_directory.has_filters(&self.people_search) || self.person_groups.members().is_some())
                    && tracked_control(ui.small_button("Clear all filters"), "people:clear-all-filters")
                        .on_hover_text("Clear search, directory and collection filters; keep the current sort order.")
                        .clicked()
                {
                    self.people_directory.clear_filters(&mut self.people_search);
                    self.person_groups.clear_filter();
                }
                let mut reveal_selected = false;
                let total = self.people.len();
                let filtered = self
                    .people_directory
                    .indices(&self.people, &self.people_search);
                let people = &self.people;
                let group_rows;
                let filtered = if let Some(members) = self.person_groups.members() {
                    group_rows = filtered
                        .iter()
                        .copied()
                        .filter(|&i| members.contains(&people[i].id))
                        .collect::<Vec<_>>();
                    group_rows.as_slice()
                } else {
                    filtered
                };

                ui.label(
                    egui::RichText::new(format!("{} / {} people", filtered.len(), total))
                        .small()
                        .color(desktop_style::tone(ui, [160, 171, 184], [73, 91, 108])),
                );
                let navigation = people_directory::ListNavigation::new(people, filtered, self.selected_person_id.as_ref());
                if self.selected_person_id.is_some() && navigation.position.is_none() {
                    ui.small("Selected individual is outside this list.");
                    if self.selected_person_id.as_ref().is_some_and(|id| people.iter().any(|person| &person.id == id)) {
                        reveal_selected = tracked_control(ui.small_button("Find selected person"), "people:reveal-selected")
                            .on_hover_text("Search for the exact selected person and clear name, sex and group filters.")
                            .clicked();
                    }
                }
                ui.add_space(2.0);

                let mut chosen = None;
                let mut requested_row = None;
                ui.horizontal_wrapped(|ui| {
                    if tracked_control(ui.add_enabled(!editing && navigation.previous.is_some(), egui::Button::new("Previous")), "people:previous").clicked() {
                        requested_row = navigation.previous;
                    }
                    if tracked_control(ui.add_enabled(!editing && navigation.next.is_some(), egui::Button::new("Next")), "people:next").clicked() {
                        requested_row = navigation.next;
                    }
                    if let Some(position) = navigation.position {
                        ui.small(format!("{} / {}", position + 1, filtered.len()));
                    }
                });
                let mut scroll = egui::ScrollArea::vertical().auto_shrink([false, false]);
                if let Some(position) = requested_row {
                    let person = &people[filtered[position]];
                    chosen = Some((person.id.clone(), person.display_name()));
                    scroll = scroll.vertical_scroll_offset(position as f32 * (28.0 + ui.spacing().item_spacing.y));
                }
                scroll.show_rows(ui, 28.0, filtered.len(), |ui, visible| {
                        for &index in &filtered[visible] {
                            let person = &people[index];
                            let name = person.display_name();
                            let selected = self.selected_person_id.as_ref() == Some(&person.id);
                            let sex_col = sex_color(&person.sex);
                            let label = egui::RichText::new(&name).color(if selected {
                                desktop_style::tone(ui, [255, 255, 255], [15, 49, 66])
                            } else {
                                desktop_style::tone(ui, [211, 211, 211], [29, 48, 64])
                            });
                            let resp = ui.add_sized(
                                [ui.available_width(), 28.0],
                                egui::Button::selectable(selected, label).truncate(),
                            );
                            let resp = resp.on_hover_text(format!(
                                "{name}\nRecorded sex: {}\nRecord: {}",
                                person.sex, person.id
                            ));
                            #[cfg(test)]
                            ACTION_RECTS.with(|r| {
                                r.borrow_mut()
                                    .insert(format!("person:{}", person.id), resp.rect)
                            });
                            if resp.clicked() {
                                chosen = Some((person.id.clone(), name));
                            }
                            // sex dot
                            let dot = egui::pos2(resp.rect.right() - 10.0, resp.rect.center().y);
                            ui.painter().circle_filled(dot, 4.0, sex_col);
                        }
                    });
                if reveal_selected {
                    if let Some(id) = &self.selected_person_id {
                        self.people_directory.focus_person(&mut self.people_search, id);
                        self.person_groups.clear_filter();
                        ui.ctx().request_repaint();
                    }
                }
                if let Some((id, name)) = chosen {
                    self.confirm_delete_person = None;
                    self.selected_person_id = Some(id);
                    self.profile_jump = Some("overview");
                    self.refresh_selected_person();
                    self.status_msg = format!("Selected: {}", name);
                }
            });

        egui::CentralPanel::default().show_inside(root, |ui| {
            let mut jump=self.profile_jump.take();
            if self.selected_person_id.is_some(){
                ui.horizontal_wrapped(|ui|{
                    for (key,label) in [("overview","Overview"),("research","Evidence"),("family","Family"),("timeline","Timeline"),("manage","Manage") ]{
                        if tracked_control(ui.button(label),&format!("profile:jump:{key}")).clicked(){jump=Some(key);}
                    }
                });
                ui.separator();
            }
            egui::ScrollArea::vertical().id_salt("individual_profile_scroll").auto_shrink([false,false]).show(ui, |ui| {
            let selected_id = self.selected_person_id.clone();
            if let Some(pid) = &selected_id {
                let person_opt = self.people.iter().find(|p| &p.id == pid).cloned();
                if let Some(person) = person_opt {
                    let header=ui.label(egui::RichText::new("INDIVIDUAL PROFILE").size(11.0).color(desktop_style::tone(ui, [144,171,186], [61,89,108])).strong());
                    if jump==Some("overview"){header.scroll_to_me_animation(Some(egui::Align::TOP),egui::style::ScrollAnimation::none());}
                    ui.label(egui::RichText::new(person.display_name()).size(31.0).strong());
                    ui.horizontal_wrapped(|ui| {
                        let _ = people_directory::copy_person_id(ui, pid);
                        if ui.button("Family tree").clicked() { self.current_tab=Tab::FamilyTree; }
                        if tracked_control(ui.add_enabled(!self.has_open_editor(), egui::Button::new("Add relative")), "profile:add-relative").clicked() {
                            self.begin_relative_entry(pid.clone());
                        }
                        if tracked_control(ui.add_enabled(!self.has_open_editor(), egui::Button::new("Link existing relative")), "profile:link-relative").clicked() {
                            self.begin_existing_relative_entry(pid.clone());
                        }
                        if tracked_action(ui, "Edit person").clicked() && self.edit_person.is_none() {
                            self.edit_person = Some((person.clone(), person.clone()));
                        }
                        ui.menu_button("More actions",|ui|{if ui.button("Review duplicate merge").clicked() && self.merge_dialog.is_none(){self.merge_dialog=Some(person_merge::Dialog::new(pid.clone()));ui.close();}});
                        ui.add_space(6.0);
                        ui.label(
                            egui::RichText::new(sex_label(&person.sex))
                                .color(sex_color(&person.sex))
                                .strong(),
                        );
                    });
                    if let Some(app)=self.app.as_ref(){
                        if self.portrait.show(ui, app, &person, &self.person_events, &self.person_relationships){
                            self.media_library.scope(MediaEntityType::Person,person.id.as_str());
                            self.current_tab=Tab::Media;
                        }
                    }
                    ui.horizontal_wrapped(|ui| {
                        if tracked_action(ui, "Person evidence").clicked() {
                            self.claim_person_only = true;
                            self.claim_filter.clear();
                            self.current_tab = Tab::Evidence;
                        }
                        if tracked_action(ui, "Person research tasks").clicked() {
                            self.task_person_only = true;
                            self.current_tab = Tab::Tasks;
                        }
                    });
                    ui.separator();
                    // Present research and family navigation together on wide screens.
                    // The detailed editing tables below remain the authoritative edit workflow.
                    let mut requested_relative=None;
                        let connections:Vec<_>=self.person_relationships.iter().map(|rel|{
                            let other=if rel.person1_id==*pid{&rel.person2_id}else{&rel.person1_id};
                            let label=self.people.iter().find(|p|&p.id==other).map(Person::display_name).unwrap_or_else(||"Unavailable record".into());
                            (relationship_label(rel,pid),other.clone(),label)
                        }).collect();

                    let mut show_dossier=|ui:&mut egui::Ui|{
                    if jump==Some("research"){ui.scroll_to_cursor_animation(Some(egui::Align::TOP),egui::style::ScrollAnimation::none());}
                    if let Some(app)=self.app.as_ref(){
                        match self.profile_research.show(ui,app,&person.id){
                            Some(profile::ResearchAction::Claim(claim)) if self.claim_edit.is_none()=>self.claim_edit=Some((Some(claim.clone()),claim)),
                            Some(profile::ResearchAction::Source(source)) if self.source_edit.is_none()=>{
                                self.source_edit=Some(SourceEdit::new(Some(source)));
                                self.current_tab=Tab::Sources;
                            }
                            Some(profile::ResearchAction::Documents(id))=>{
                                self.media_library.scope(MediaEntityType::Source,id.as_str());
                                self.current_tab=Tab::Media;
                            }
                            Some(profile::ResearchAction::PersonDocuments)=>{
                                self.media_library.scope(MediaEntityType::Person,person.id.as_str());
                                self.current_tab=Tab::Media;
                            }
                            Some(profile::ResearchAction::Tasks)=>{self.task_person_only=true;self.current_tab=Tab::Tasks;}
                            _=>{}
                        }
                    }
                    };
                    let mut show_family=|ui:&mut egui::Ui|{
                        if jump==Some("family"){ui.scroll_to_cursor_animation(Some(egui::Align::TOP),egui::style::ScrollAnimation::none());}
                        egui::Frame::new().fill(ui.visuals().faint_bg_color).corner_radius(8.).inner_margin(12).show(ui,|ui|{
                            ui.set_min_width(ui.available_width());
                            ui.label(egui::RichText::new("Family overview").size(21.).strong());
                            ui.small(format!("{} recorded connections",connections.len()));
                            if connections.is_empty(){ui.label("No linked relatives recorded.");}
                            let mut groups:std::collections::BTreeMap<&str,Vec<(&PersonId,&str)>>=std::collections::BTreeMap::new();
                            for (role,id,name) in &connections{groups.entry(role.as_str()).or_default().push((id,name.as_str()));}
                            // Group labels describe the stored relationship; never infer missing links.
                            let mut roles:Vec<_>=groups.keys().copied().collect();
                            roles.sort_by_key(|role|match *role{"Parent"=>0,"Spouse"=>1,"Child"=>2,_=>3});
                            ui.push_id(("family-overview",pid.as_str()),|ui|{
                                for role in roles{
                                    let rows=&groups[role];
                                    ui.add_space(5.);
                                    ui.label(egui::RichText::new(format!("{role} ({})",rows.len())).strong().size(12.).color(desktop_style::tone(ui, [151,203,222], [22,94,120])));
                                    for (id,name) in rows{
                                        ui.push_id(id.as_str(),|ui|{
                                            if tracked_control(ui.add_sized([ui.available_width(),28.],egui::Button::new(*name).wrap()),&format!("profile:relative:{id}")).clicked(){
                                                requested_relative=Some((*id).clone());
                                            }
                                        });
                                    }
                                }
                            });
                        });
                    };
                    if ui.available_width()>=720.0{
                        ui.columns(2,|columns|{
                            show_dossier(&mut columns[0]);
                            show_family(&mut columns[1]);
                        });
                    }else{
                        show_dossier(ui);
                        show_family(ui);
                    }
                    if let Some(id)=requested_relative{
                        self.selected_person_id=Some(id);
                        self.profile_jump=Some("overview");
                        self.confirm_delete_person=None;
                        self.refresh_selected_person();
                        return;
                    }
                    ui.collapsing("Record identifier", |ui| { ui.monospace(person.id.as_str()); });

                    if let Some(n) = &person.notes {
                        if !n.is_empty() {
                            ui.add_space(4.0);
                            egui::CollapsingHeader::new("Research notes")
                                .id_salt(("person_notes", person.id.as_str()))
                                .show(ui, |ui| {
                                    ui.label(n);
                                });
                        }
                    }

                    ui.separator();

                    // Names
                    if !person.names.is_empty() {
                        ui.label(egui::RichText::new("Names").strong());
                        for name in &person.names {
                            let g = name.given.as_deref().unwrap_or("");
                            let s = name.surname.as_deref().unwrap_or("");
                            ui.label(format!("  {} {} ({:?})", g, s, name.name_type));
                        }
                        ui.add_space(4.0);
                    }

                    // Events
                    if jump==Some("timeline"){ui.scroll_to_cursor_animation(Some(egui::Align::TOP),egui::style::ScrollAnimation::none());}
                    ui.horizontal_wrapped(|ui| {
                        ui.label(egui::RichText::new(format!("Life timeline ({})", self.person_events.len())).strong());
                        if tracked_control(ui.small_button("➕ Add"), "event:add").clicked()
                            && !self.show_add_event {
                                self.event_owner = Some(pid.clone());
                                self.show_add_event = true;
                                self.event_form = EventForm::default();
                            }
                    });
                    if self.person_events.is_empty(){ui.small("No recorded life events.");}
                    for ev in self.person_events.clone(){
                        let others=std::iter::once(&ev.person_id).chain(ev.partner_id.iter()).chain(ev.additional_parent_id.iter()).filter(|id|*id!=pid).map(|id|self.person_label(id)).collect::<Vec<_>>();
                        let title=if others.is_empty(){ev.event_type.to_string()}else{format!("{} with {}",ev.event_type,others.join(" and "))};
                        egui::Frame::new().fill(ui.visuals().faint_bg_color).corner_radius(8.).inner_margin(10.).show(ui,|ui|{
                            ui.set_min_width(ui.available_width());
                            ui.horizontal_wrapped(|ui|{
                                ui.label(egui::RichText::new(title).strong().size(16.).color(event_type_color(&ev.event_type)));
                                ui.label(egui::RichText::new(ev.date.as_ref().map(ToString::to_string).unwrap_or_else(||"Undated".into())).strong());
                            });
                            if let Some(id)=&ev.place_id{
                                match self.app.as_ref().map(|a|a.get_place(id)){
                                    Some(Ok(location))=>{
                                        if ui.link(&location.name).clicked(){
                                            self.geography.focus_location(&location);self.current_tab=Tab::Geography;
                                        }
                                    }
                                    Some(Err(e))=>{ui.small(format!("Place unavailable: {e}"));}
                                    None=>{}
                                }
                            }
                            let details=[ev.description.as_deref(),ev.notes.as_deref()].into_iter().flatten().collect::<Vec<_>>().join("\n");
                            if !details.is_empty(){egui::CollapsingHeader::new("Recorded notes").id_salt(ev.id.as_str()).show(ui,|ui|{ui.label(details);});}
                            ui.horizontal_wrapped(|ui|{
                                if tracked_control(ui.small_button("Edit"),&format!("event:edit:{}",ev.id)).clicked()&&self.edit_event.is_none(){self.edit_event=Some(EventEdit::new(ev.clone()));}
                                if ui.small_button("Media").clicked(){self.media_library.scope(MediaEntityType::Event,ev.id.as_str());self.current_tab=Tab::Media;}
                                if ui.small_button("Citations").clicked(){self.citation_event=Some(ev.id.clone());}
                            });
                        });
                    }
                    ui.add_space(8.0);

                    if ui.button("Manage person media").clicked(){self.media_library.scope(MediaEntityType::Person,pid.as_str());self.current_tab=Tab::Media;}

                    // Relationships
                    if jump==Some("manage"){ui.scroll_to_cursor_animation(Some(egui::Align::TOP),egui::style::ScrollAnimation::none());}
                    ui.horizontal_wrapped(|ui| {
                        ui.label(egui::RichText::new(format!("Manage family relationships ({})", self.person_relationships.len())).size(20.0).strong());
                        if ui.add_enabled(!self.has_open_editor(), egui::Button::new("Link existing")).clicked() {
                            self.begin_existing_relative_entry(pid.clone());
                        }
                    });
                    egui::Grid::new("rels_grid")
                        .num_columns(3)
                        .min_col_width(110.0)
                        .striped(true)
                        .spacing([12.0, 7.0])
                        .show(ui, |ui| {
                            for rel in &self.person_relationships.clone() {
                                ui.label(
                                    egui::RichText::new(relationship_label(rel,pid))
                                        .color(egui::Color32::from_rgb(180, 140, 220)),
                                );
                                let other_id = if rel.person1_id == *pid {
                                    &rel.person2_id
                                } else {
                                    &rel.person1_id
                                };
                                let other_name = self
                                    .app
                                    .as_ref()
                                    .and_then(|a| a.get_person(other_id).ok())
                                    .map(|p| p.display_name())
                                    .unwrap_or_else(|| other_id.to_string());
                                let response = ui.link(&other_name);
                                let response = if let Some(notes) = &rel.notes {
                                    response.on_hover_text(notes)
                                } else {
                                    response
                                };
                                if response.clicked(){
                                    self.selected_person_id=Some(other_id.clone());
                                    self.confirm_delete_person=None;
                                    self.refresh_selected_person();
                                }
                                ui.horizontal(|ui| {
                                    if ui.small_button("Edit").clicked() && self.edit_relationship.is_none() {
                                        self.edit_rel_search=Default::default();
                                        self.edit_relationship=Some((rel.clone(),rel.clone()));
                                    }
                                    if ui.small_button("Remove").clicked() && self.delete_relationship.is_none() {
                                        self.delete_relationship=Some(rel.clone());
                                    }
                                });
                                ui.end_row();
                            }
                        });

                    ui.add_space(12.0);
                    ui.separator();
                    if tracked_control(ui.button(egui::RichText::new("🗑  Delete Person").color(egui::Color32::RED)), "person:delete").clicked()
                    {
                        self.confirm_delete_person = Some(pid.clone());
                    }
                    if self.confirm_delete_person.as_ref() == Some(pid) {
                        let context=ui.ctx().clone();
                        egui::Window::new("Delete individual")
                            .anchor(egui::Align2::CENTER_CENTER,egui::Vec2::ZERO)
                            .collapsible(false).resizable(false).default_width(390.)
                            .show(&context,|ui|{
                        ui.strong(person.display_name());
                        ui.label("Delete this person, their events, citations and relationships? A recovery snapshot is required.");
                        ui.horizontal(|ui| {
                            if tracked_control(ui.button("Cancel"), "person:cancel-delete").clicked() {
                                self.confirm_delete_person = None;
                            }
                            if tracked_action(ui, "Confirm deletion").clicked() {
                                self.confirm_delete_person = None;
                                if let Some(app) = &self.app {
                                    match app.delete_person(pid) {
                                        Ok(_) => {
                                            self.status_msg = format!("Person deleted. Recovery snapshot: {}", app.recovery_directory().map(|p| p.display().to_string()).unwrap_or_default());
                                            self.selected_person_id = None;
                                            self.person_events.clear();
                                            self.person_relationships.clear();
                                            self.refresh_people();
                                        }
                                        Err(e) => self.status_msg = e.to_string(),
                                    }
                                }
                            }
                        });
                        });
                    }
                } else {
                    self.selected_person_id = None;
                }
            } else {
                ui.add_space(100.0);
                ui.vertical_centered(|ui| {
                    ui.label(
                        egui::RichText::new("Select a person from the list, or add a new one.")
                            .color(desktop_style::tone(ui,[160,171,184],[73,91,108])),
                    );
                });
            }
            });
        });

        self.edit_windows(ctx);

        // ── Add Person window ──────────────────────────────────────────────────
        if self.show_add_person {
            let mut open = true;
            let relative_to = self.person_form.relative_to.clone();
            let title = if relative_to.is_some() {
                "Add relative"
            } else {
                "Add Person"
            };
            egui::Window::new(title)
                .id(egui::Id::new("add_person"))
                .open(&mut open)
                .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
                .default_width(390.0)
                .resizable(false)
                .collapsible(false)
                .show(ctx, |ui| {
                    egui::ScrollArea::vertical().max_height((ctx.content_rect().height()-140.0).max(180.0)).show(ui, |ui| {
                    if let Some(anchor) = &relative_to {
                        ui.strong(format!("Relative of {}", self.person_label(anchor)));
                        ui.label("Choose the recorded relationship. No other family links will be inferred.");
                        egui::ComboBox::from_id_salt("new_relative_kind")
                            .selected_text(self.person_form.relative_kind.map(RelativeKind::label).unwrap_or("Select relationship"))
                            .show_ui(ui, |ui| {
                                for kind in RelativeKind::ALL {
                                    ui.selectable_value(&mut self.person_form.relative_kind, Some(kind), kind.label());
                                }
                            });
                        ui.label("Relationship evidence / notes");
                        egui::ScrollArea::vertical().id_salt("relative_evidence_notes").max_height(76.).show(ui, |ui| {
                            ui.add(egui::TextEdit::multiline(&mut self.person_form.relationship_notes).desired_rows(2).desired_width(280.));
                        });
                        ui.separator();
                    }
                    egui::Grid::new("add_person_grid")
                        .num_columns(2)
                        .spacing([8.0, 6.0])
                        .show(ui, |ui| {
                            ui.label("Given name:");
                            tracked_control(
                                ui.text_edit_singleline(&mut self.person_form.given),
                                "person:given",
                            );
                            ui.end_row();
                            ui.label("Surname:");
                            tracked_control(
                                ui.text_edit_singleline(&mut self.person_form.surname),
                                "person:surname",
                            );
                            ui.end_row();
                            ui.label("Sex:");
                            tracked_control(
                                ui.text_edit_singleline(&mut self.person_form.sex),
                                "person:sex",
                            );
                            ui.end_row();
                            ui.label("Notes:");
                            egui::ScrollArea::vertical().id_salt("new_person_notes").max_height(76.).show(ui, |ui| {
                                tracked_control(
                                    ui.add(egui::TextEdit::multiline(&mut self.person_form.notes).desired_rows(3).desired_width(280.)),
                                    "person:notes",
                                );
                            });
                            ui.end_row();
                        });
                    ui.label(
                        egui::RichText::new("Sex: Male / Female / Unknown")
                            .small()
                            .color(desktop_style::tone(ui, [160, 171, 184], [73, 91, 108])),
                    );
                    });
                    ui.separator();
                    let ready = relative_to.is_none() || self.person_form.relative_kind.is_some();
                    let mut save = false;
                    ui.horizontal(|ui| {
                        if tracked_control(ui.button("Cancel"), "person:cancel").clicked() {
                            self.show_add_person = false;
                            self.person_form = PersonForm::default();
                        }
                        save = tracked_control(ui.add_enabled(ready, egui::Button::new("Save")), "person:save").clicked();
                    });
                    if save {
                        let sex: Sex = match self.person_form.sex.trim().parse() {
                            Ok(value) => value,
                            Err(error) => {
                                self.status_msg = error.to_string();
                                return;
                            }
                        };
                        let given = opt_str(&self.person_form.given);
                        let surname = opt_str(&self.person_form.surname);
                        let notes = opt_str(&self.person_form.notes);
                        let mut saved = false;
                        if let Some(app) = &self.app {
                            let result = if let Some(anchor) = &relative_to {
                                let Some(kind) = self.person_form.relative_kind else { return; };
                                let mut person = Person::new(sex);
                                if given.is_some() || surname.is_some() {
                                    person.names.push(PersonName {given:given.map(str::to_owned),surname:surname.map(str::to_owned),name_type:NameType::Birth,prefix:None,suffix:None});
                                }
                                person.notes = notes.map(str::to_owned);
                                let (rel_type, relative_first) = kind.relationship();
                                app.add_related_person(anchor, person, rel_type, relative_first, opt_str(&self.person_form.relationship_notes)).map(|(person,_)| person)
                            } else {
                                app.add_person(given, surname, sex, notes)
                            };
                            match result {
                                Ok(_) => {
                                    self.status_msg = if relative_to.is_some() { "Individual and relationship saved.".into() } else { "Person added.".into() };
                                    saved = true;
                                }
                                Err(e) => self.status_msg = e.to_string(),
                            }
                        }
                        if saved {
                            self.show_add_person = false;
                            self.person_form = PersonForm::default();
                            self.refresh_people();
                            if let Some(anchor) = &relative_to {
                                self.selected_person_id = Some(anchor.clone());
                                self.profile_jump = Some("family");
                                self.refresh_selected_person();
                            }
                        }
                    }
                });
            if !open {
                self.show_add_person = false;
                self.person_form = PersonForm::default();
            }
        }

        // ── Add Event window ───────────────────────────────────────────────────
        if self.show_add_event {
            if let Some(pid) = self.event_owner.clone() {
                let mut open = true;
                egui::Window::new("Add Event")
                    .open(&mut open)
                    .resizable(false)
                    .show(ctx, |ui| {
                        ui.label(format!("For: {}", self.person_label(&pid)));
                        egui::Grid::new("add_event_grid")
                            .num_columns(2)
                            .spacing([8.0, 6.0])
                            .show(ui, |ui| {
                                ui.label("Type:");
                                tracked_control(
                                    ui.text_edit_singleline(&mut self.event_form.event_type),
                                    "event:type",
                                );
                                ui.end_row();
                                ui.label("Date:");
                                tracked_control(
                                    ui.text_edit_singleline(&mut self.event_form.date_str),
                                    "event:date",
                                );
                                ui.end_row();
                                ui.label("Existing place:");
                                if let Some(app) = &self.app {
                                    match app.list_places() {
                                        Ok(places) => {
                                            let label = self
                                                .event_form
                                                .place_id
                                                .as_ref()
                                                .map(|id| place_label(&places, id))
                                                .unwrap_or_else(|| "No place selected".into());
                                            egui::ComboBox::from_id_salt("new_event_place")
                                                .selected_text(label)
                                                .show_ui(ui, |ui| {
                                                    ui.selectable_value(
                                                        &mut self.event_form.place_id,
                                                        None,
                                                        "No existing place",
                                                    );
                                                    for p in &places {
                                                        ui.selectable_value(
                                                            &mut self.event_form.place_id,
                                                            Some(p.id.clone()),
                                                            place_label(&places, &p.id),
                                                        );
                                                    }
                                                });
                                        }
                                        Err(e) => {
                                            ui.colored_label(egui::Color32::RED, e.to_string());
                                        }
                                    }
                                }
                                ui.end_row();
                                ui.label("Or new place:");
                                ui.add_enabled(
                                    self.event_form.place_id.is_none(),
                                    egui::TextEdit::singleline(&mut self.event_form.new_place),
                                );
                                ui.end_row();
                                ui.label("Notes:");
                                tracked_control(
                                    ui.text_edit_multiline(&mut self.event_form.notes),
                                    "event:notes",
                                );
                                ui.end_row();
                            });
                        ui.label(
                            egui::RichText::new(
                                "Type: Birth / Death / Marriage / Census / Residence / …\n\
                                 Date: YYYY, YYYY-MM, YYYY-MM-DD, or original date wording",
                            )
                            .small()
                            .color(desktop_style::tone(
                                ui,
                                [160, 171, 184],
                                [73, 91, 108],
                            )),
                        );
                        ui.add_space(4.0);
                        if tracked_control(ui.button("Save"), "event:save").clicked() {
                            let et = parse_event_type(&self.event_form.event_type);
                            let date = parse_date(&self.event_form.date_str);
                            let place = opt_str(&self.event_form.new_place);
                            let notes = opt_str(&self.event_form.notes);
                            let mut saved = false;
                            if let Some(app) = &self.app {
                                let result =
                                    if self.event_form.place_id.is_some() || place.is_none() {
                                        app.add_event_at_place(
                                            pid.clone(),
                                            et,
                                            date,
                                            self.event_form.place_id.clone(),
                                            notes,
                                        )
                                    } else {
                                        app.add_event(pid.clone(), et, date, place, notes)
                                    };
                                match result {
                                    Ok(_) => {
                                        self.status_msg = "Event added.".to_string();
                                        saved = true;
                                    }
                                    Err(e) => self.status_msg = e.to_string(),
                                }
                            }
                            if saved {
                                self.show_add_event = false;
                                self.refresh_selected_person();
                            }
                        }
                    });
                if !open {
                    self.show_add_event = false;
                }
            }
        }

        // ── Add Relationship window ────────────────────────────────────────────
        if self.show_add_relationship {
            if let Some(pid) = self.relationship_owner.clone() {
                let mut open = true;
                egui::Window::new("Link existing relative")
                    .id(egui::Id::new("add_relationship"))
                    .open(&mut open)
                    .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
                    .default_width(410.0)
                    .resizable(false)
                    .collapsible(false)
                    .show(ctx, |ui| {
                        egui::ScrollArea::vertical()
                            .max_height((ctx.content_rect().height() - 140.0).max(180.0))
                            .show(ui, |ui| {
                        ui.strong(format!("Relative of {}", self.person_label(&pid)));
                        ui.label("Select the existing person and their explicit role relative to this individual. No other links will be inferred.");
                        egui::Grid::new("add_rel_grid")
                            .num_columns(2)
                            .spacing([8.0, 6.0])
                            .show(ui, |ui| {
                                ui.label("Other person:");
                                let label = self
                                    .people
                                    .iter()
                                    .find(|p| p.id.as_str() == self.rel_person2_id_str)
                                    .map(|p| p.display_name())
                                    .unwrap_or_else(|| "Select person".into());
                                let picker = egui::ComboBox::from_id_salt("relationship_person")
                                    .selected_text(label)
                                    .show_ui(ui, |ui| {
                                        ui.add(
                                            egui::TextEdit::singleline(
                                                &mut self.relationship_search,
                                            )
                                            .hint_text("Search recorded names"),
                                        );
                                        let search = kinforge_core::models::RecordedNameSearch::new(
                                            &self.relationship_search,
                                        );
                                        let matches: Vec<_> = self
                                            .people
                                            .iter()
                                            .filter(|p| {
                                                p.id != pid
                                                    && (search.is_empty()
                                                        || p.names
                                                            .iter()
                                                            .any(|n| search.matches(n)))
                                            })
                                            .collect();
                                        ui.small(format!("{} matching people", matches.len()));
                                        egui::ScrollArea::vertical().max_height(240.).show_rows(
                                            ui,
                                            24.,
                                            matches.len(),
                                            |ui, range| {
                                                for p in &matches[range] {
                                                    let full_id = p.id.as_str();
                                                    let label = format!(
                                                        "{}  [{}]",
                                                        p.display_name(),
                                                        &full_id[..8]
                                                    );
                                                    tracked_control(
                                                        ui.selectable_value(
                                                            &mut self.rel_person2_id_str,
                                                            full_id.clone(),
                                                            label,
                                                        ),
                                                        &format!("relationship-person:{full_id}"),
                                                    )
                                                    .on_hover_text(full_id);
                                                }
                                            },
                                        );
                                    });
                                tracked_control(picker.response, "relationship-person-picker");
                                ui.end_row();
                                if let Some(candidate) = self
                                    .people
                                    .iter()
                                    .find(|p| p.id.as_str() == self.rel_person2_id_str)
                                {
                                    ui.label("Selected record:");
                                    let detail = self
                                        .app
                                        .as_ref()
                                        .map(|app| app.list_events_for_person(&candidate.id));
                                    match detail {
                                        Some(Ok(events)) => {
                                            let dates = family_tree::vital_labels(&events);
                                            ui.add(
                                                egui::Label::new(
                                                    dates
                                                        .get(&candidate.id)
                                                        .map(String::as_str)
                                                        .unwrap_or("No recorded vital dates"),
                                                )
                                                .wrap(),
                                            );
                                        }
                                        Some(Err(e)) => {
                                            ui.colored_label(
                                                ui.visuals().error_fg_color,
                                                format!("Cannot read vital dates: {e}"),
                                            );
                                        }
                                        None => {
                                            ui.label("Library not open");
                                        }
                                    }
                                    ui.end_row();
                                }
                                ui.label("Relationship:");
                                let selected = self.selected_relative_kind();
                                let role_picker = egui::ComboBox::from_id_salt("relationship_kind")
                                    .selected_text(selected.map(RelativeKind::label).unwrap_or("Select relationship"))
                                    .show_ui(ui, |ui| {
                                        for kind in RelativeKind::ALL {
                                            if tracked_control(
                                                ui.selectable_label(selected == Some(kind), kind.label()),
                                                &format!("relationship-role:{}", kind.label()),
                                            ).clicked() {
                                                let (relation, relative_first) = kind.relationship();
                                                self.rel_type_str = relation.to_string();
                                                self.rel_reverse = relative_first;
                                                ui.close();
                                            }
                                        }
                                    });
                                tracked_control(role_picker.response, "relationship-role-picker");
                                ui.end_row();
                                ui.label("Evidence / notes:");
                                egui::ScrollArea::vertical().id_salt("link_existing_notes").max_height(90.).show(ui, |ui| {
                                    ui.add(egui::TextEdit::multiline(&mut self.rel_notes).desired_rows(3).desired_width(280.));
                                });
                                ui.end_row();
                            });
                            });
                        ui.separator();
                        let valid_selection = self
                            .people
                            .iter()
                            .any(|p| p.id != pid && p.id.as_str() == self.rel_person2_id_str);
                        let valid_role = self.selected_relative_kind().is_some();
                        let mut save = false;
                        ui.horizontal(|ui| {
                            if tracked_control(ui.button("Cancel"), "cancel-new-relationship").clicked() {
                                self.show_add_relationship = false;
                            }
                            save = tracked_control(
                                ui.add_enabled(valid_selection && valid_role, egui::Button::new("Save relationship")),
                                "save-new-relationship",
                            ).clicked();
                        });
                        if save {
                            let rt = match self.rel_type_str.trim().parse::<RelationshipType>() {
                                Ok(value) => value,
                                Err(error) => {
                                    self.status_msg = error.to_string();
                                    return;
                                }
                            };
                            let p2_result = PersonId::from_str(self.rel_person2_id_str.trim());
                            match p2_result {
                                Err(_) => {
                                    self.status_msg =
                                        "Select a recorded person before saving.".to_string()
                                }
                                Ok(p2) => {
                                    let notes = opt_str(&self.rel_notes);
                                    let mut saved = false;
                                    if let Some(app) = &self.app {
                                        let (first, second) = if self.rel_reverse {
                                            (p2, pid.clone())
                                        } else {
                                            (pid.clone(), p2)
                                        };
                                        match app.link_existing_relative(rt, first, second, notes) {
                                            Ok(_) => {
                                                self.status_msg = "Relationship added.".to_string();
                                                saved = true;
                                            }
                                            Err(e) => self.status_msg = e.to_string(),
                                        }
                                    }
                                    if saved {
                                        self.show_add_relationship = false;
                                        self.selected_person_id = Some(pid.clone());
                                        self.profile_jump = Some("family");
                                        self.refresh_selected_person();
                                    }
                                }
                            }
                        }
                    });
                if !open {
                    self.show_add_relationship = false;
                }
            }
        }
    }
}

// ── Sources tab ───────────────────────────────────────────────────────────────

impl KinforgeApp {
    fn tab_repository_addition(&mut self, root: &mut egui::Ui) {
        let Some(mut draft) = self.repository_addition.take() else {
            return;
        };
        let mut prepare = false;
        let mut commit = false;
        let mut cancel = false;
        let mut revise = false;
        egui::CentralPanel::default().show_inside(root, |ui| {
            ui.heading("Append sourced repository contact details");
            ui.small("Only the exact reviewed source records will change. Earlier recorded text is retained verbatim; matching descriptions do not prove a shared identity.");
            if let Some(review) = &draft.review {
                egui::ScrollArea::vertical().max_height((ui.available_height()-130.).max(80.)).show(ui, |ui| {
                    ui.heading("Proposed complete repository description");
                    ui.label(review.proposed());
                    ui.separator();
                    ui.heading(format!("{} exact source records", review.sources().len()));
                    for source in review.sources() {
                        ui.label(format!("{} ({})", source.title, source.id));
                    }
                });
                tracked_control(ui.checkbox(&mut draft.acknowledged, "I reviewed every source and verified that the sourced addition applies to all of them."), "repo-add:ack");
                ui.horizontal_wrapped(|ui| {
                    commit = tracked_control(ui.add_enabled(draft.acknowledged, egui::Button::new("Apply with recovery")), "repo-add:commit").clicked();
                    revise = tracked_control(ui.button("Revise"), "repo-add:revise").clicked();
                    cancel = tracked_control(ui.button("Cancel"), "repo-add:cancel").clicked();
                });
            } else {
                egui::ScrollArea::vertical().max_height((ui.available_height()-60.).max(80.)).show(ui, |ui| {
                    ui.heading("Recorded description (unchanged)");
                    ui.label(draft.sources.first().and_then(|s| s.repository.as_deref()).unwrap_or("No repository recorded"));
                    ui.label(format!("{} sources in this exact description group", draft.sources.len()));
                    ui.label("New contact details (address, telephone, email, website, etc.)");
                    tracked_control(ui.text_edit_multiline(&mut draft.details), "repo-add:details");
                    ui.label("Evidence / provenance (required)");
                    tracked_control(ui.text_edit_multiline(&mut draft.provenance), "repo-add:provenance");
                });
                ui.horizontal_wrapped(|ui| {
                    prepare = tracked_control(ui.button("Review exact changes"), "repo-add:prepare").clicked();
                    cancel = tracked_control(ui.button("Cancel"), "repo-add:cancel").clicked();
                });
            }
            ui.label(&self.status_msg);
        });
        if cancel {
            return;
        }
        if revise {
            draft.review = None;
            draft.acknowledged = false;
        } else if prepare {
            match self
                .app
                .as_ref()
                .expect("open library")
                .prepare_repository_addition(&draft.sources, &draft.details, &draft.provenance)
            {
                Ok(review) => {
                    draft.review = Some(review);
                    self.status_msg.clear();
                }
                Err(error) => self.status_msg = error.to_string(),
            }
        } else if commit {
            match self
                .app
                .as_ref()
                .expect("open library")
                .commit_repository_addition(draft.review.as_ref().expect("reviewed addition"))
            {
                Ok(count) => {
                    self.refresh_sources();
                    self.repository_query.clear();
                    self.repository_filter = None;
                    self.status_msg =
                        format!("Sourced contact details appended to {count} source records.");
                    return;
                }
                Err(error) => self.status_msg = error.to_string(),
            }
        }
        self.repository_addition = Some(draft);
    }

    fn tab_repository_directory(&mut self, root: &mut egui::Ui) {
        let mut record_edit = None;
        let mut linked = None;
        let mut addition = None;
        let mut chosen = None;
        let mut back = false;
        let editing = self.has_open_editor();
        egui::CentralPanel::default().show_inside(root, |ui| {
            ui.horizontal_wrapped(|ui| {
                back = tracked_control(ui.button("All sources"), "repository:back").clicked();
                ui.heading("Archival repositories");
            });
            ui.small("Grouped by identical recorded descriptions, not established shared repository identities. Address and contact text is retained verbatim.");
            tracked_control(ui.add(egui::TextEdit::singleline(&mut self.repository_query).hint_text("Find repository or recorded address")), "repository:search");
            let groups = repository_directory::groups(&self.sources, &self.repository_query);
            ui.label(format!("{} matching descriptions", groups.len()));
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.heading("Structured archival identities");
                if tracked_control(ui.add_enabled(!editing && self.backup_job.is_none(),egui::Button::new("Add repository identity")),"repo-record:add").clicked() {
                    record_edit = Some(repository_identity::Edit::new(None));
                }
                if let Some(app) = &self.app {
                    match app.database().list_archival_repositories() {
                        Ok(records) => {
                            for record in records {
                                let search = [&record.name,&record.street_address,&record.locality,&record.region,&record.postal_code,&record.country,&record.telephone,&record.email,&record.website];
                                let query = self.repository_query.trim().to_lowercase();
                                if !search.iter().any(|text| text.to_lowercase().contains(&query)) && record.id.as_str() != query { continue; }
                                ui.push_id(record.id.as_str(), |ui| {
                                    ui.group(|ui| {
                                        ui.heading(&record.name);
                                        ui.label(format!("{} | {} | {}",record.street_address,record.locality,record.country));
                                        ui.label(format!("{} source links",self.sources.iter().filter(|s| s.links_repository(&record.id)).count()));
                                        ui.monospace(record.id.as_str());
                                        if tracked_control(ui.add_enabled(!editing,egui::Button::new("Show identity-linked sources")),&format!("repo-record:linked:{}",record.id)).clicked() {
                                            linked = Some(record.id.clone());
                                        }
                                        if tracked_control(ui.add_enabled(!editing && self.backup_job.is_none(),egui::Button::new("Edit identity")),&format!("repo-record:edit:{}",record.id)).clicked() {
                                            record_edit = Some(repository_identity::Edit::new(Some(record.clone())));
                                        }
                                    });
                                });
                            }
                        }
                        Err(error) => { ui.colored_label(egui::Color32::RED,error.to_string()); }
                    }
                }
                ui.separator();
                ui.heading("Verbatim repository descriptions");
                for (index, group) in groups.iter().enumerate() {
                    ui.push_id(index, |ui| {
                        ui.group(|ui| {
                            ui.label(group.description.unwrap_or("No repository recorded"));
                            ui.label(format!("{} source records", group.sources.len()));
                            if tracked_control(ui.add_enabled(!editing, egui::Button::new("Show linked sources")), &format!("repository:group:{index}")).clicked() {
                                chosen = Some((group.description.map(str::to_owned), None));
                            }
                            if tracked_control(ui.add_enabled(!editing && self.backup_job.is_none() && group.description.is_some(), egui::Button::new("Append sourced contact details")), &format!("repository:addition:{index}")).clicked() {
                                addition = Some(group.sources.iter().map(|s| (*s).clone()).collect::<Vec<_>>());
                            }
                            egui::CollapsingHeader::new("Linked source records").id_salt("linked").show(ui, |ui| {
                                for source in &group.sources {
                                    ui.push_id(source.id.as_str(), |ui| {
                                        if tracked_control(ui.add_enabled(!editing, egui::Button::new(&source.title)), &format!("repository:source:{}", source.id)).on_hover_text(source.id.as_str()).clicked() {
                                            chosen = Some((group.description.map(str::to_owned), Some(source.id.clone())));
                                        }
                                    });
                                }
                            });
                        });
                    });
                }
            });
        });
        if let Some(edit) = record_edit {
            self.status_msg.clear();
            self.repository_record_edit = Some(edit);
        } else if let Some(id) = linked {
            self.repository_identity_filter = Some(id);
            self.repository_filter = None;
            self.selected_source = None;
            self.sources_search.clear();
            self.repository_directory_open = false;
        } else if let Some(sources) = addition {
            self.status_msg.clear();
            self.repository_addition = Some(RepositoryAdditionDraft {
                sources,
                details: String::new(),
                provenance: String::new(),
                review: None,
                acknowledged: false,
            });
        } else if let Some((description, source)) = chosen {
            self.repository_identity_filter = None;
            self.repository_filter = Some(description);
            self.selected_source = source;
            self.sources_search.clear();
            self.repository_directory_open = false;
        } else if back {
            self.repository_directory_open = false;
            self.repository_filter = None;
            self.repository_identity_filter = None;
        }
    }

    fn tab_sources(&mut self, root: &mut egui::Ui) {
        if self.repository_directory_open {
            self.tab_repository_directory(root);
            return;
        }
        let editing = self.has_open_editor();
        egui::Panel::left("sources_list")
            .resizable(true)
            .default_size(300.0)
            .show_inside(root, |ui| {
                ui.heading("Sources");
                if tracked_control(
                    ui.add_enabled(!editing, egui::Button::new("Repositories")),
                    "source:repositories",
                )
                .clicked()
                {
                    self.repository_directory_open = true;
                    self.repository_query.clear();
                }
                if self.repository_filter.is_some() || self.repository_identity_filter.is_some() {
                    ui.small(if self.repository_identity_filter.is_some() {
                        "Exact repository identity filter active"
                    } else {
                        "Exact repository description filter active"
                    });
                    if tracked_control(ui.button("Clear repository filter"), "repository:clear")
                        .clicked()
                    {
                        self.repository_filter = None;
                        self.repository_identity_filter = None;
                    }
                }
                ui.add(
                    egui::TextEdit::singleline(&mut self.sources_search)
                        .hint_text("Find title, repository, year..."),
                );
                if tracked_action(ui, "Add source").clicked() && self.source_edit.is_none() {
                    self.source_edit = Some(SourceEdit::new(None));
                }
                let query = self.sources_search.trim().to_lowercase();
                let matches: Vec<_> = self
                    .sources
                    .iter()
                    .filter(|source| repository_directory::matches(source, &self.repository_filter))
                    .filter(|source| {
                        self.repository_identity_filter
                            .as_ref()
                            .is_none_or(|id| source.links_repository(id))
                    })
                    .filter(
                        |source| match repository_directory::source_id_query(&query) {
                            Some(Some(id)) => source.id == id,
                            Some(None) => false,
                            None => source_matches(source, &query),
                        },
                    )
                    .collect();
                ui.small(format!(
                    "{} / {} sources",
                    matches.len(),
                    self.sources.len()
                ));
                egui::ScrollArea::vertical().show(ui, |ui| {
                    if matches.is_empty() {
                        ui.label("No matching sources.");
                    }
                    for source in matches {
                        if tracked_control(
                            ui.selectable_label(
                                self.selected_source.as_ref() == Some(&source.id),
                                &source.title,
                            ),
                            &format!("source:select:{}", source.id),
                        )
                        .on_hover_text(source.id.as_str())
                        .clicked()
                        {
                            self.selected_source = Some(source.id.clone());
                        }
                    }
                });
            });
        egui::CentralPanel::default().show_inside(root, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                let Some(id) = self.selected_source.clone() else { ui.label("Select or add a source."); return };
                let Some(app) = &self.app else { return };
                let source = match app.get_source(&id) {
                    Ok(s) => s, Err(e) => { ui.colored_label(egui::Color32::RED, e.to_string()); return }
                };
                ui.small(egui::RichText::new("SOURCE RECORD").strong().color(desktop_style::tone(ui, [151,175,196], [58,83,104])));
                ui.heading(&source.title);
                for holding in &source.repository_holdings {
                    ui.group(|ui| {
                        match app.database().get_archival_repository(&holding.repository_id) {
                            Ok(record) => { ui.strong(format!("Holding: {} ({})",record.name,record.id)); }
                            Err(error) => { ui.colored_label(egui::Color32::RED,error.to_string()); }
                        }
                        for call in &holding.call_numbers {
                            ui.label(format!("Call number: {}",call.number));
                            for media in &call.media_types { ui.label(format!("Media: {media}")); }
                        }
                        if let Some(notes)=&holding.notes { ui.label(notes); }
                    });
                }
                if let Some(repository_id) = &source.repository_id {
                    match app.database().get_archival_repository(repository_id) {
                        Ok(record) => { ui.label(format!("Reviewed archival identity: {} ({})",record.name,record.id)); }
                        Err(error) => { ui.colored_label(egui::Color32::RED,error.to_string()); }
                    }
                }

                egui::Frame::new().fill(ui.visuals().faint_bg_color).corner_radius(8.).inner_margin(12.).show(ui,|ui|{
                    ui.set_min_width(ui.available_width());
                    for (label,value) in [("Repository",&source.repository),("Author",&source.author),("Publication",&source.publication)]{
                        if let Some(value)=value{
                            ui.small(label);
                            ui.label(egui::RichText::new(value).strong());
                        }
                    }
                    if let Some(year)=source.year{ui.small("Recorded year");ui.label(year.to_string());}
                });
                if let Some(notes)=&source.notes{
                    ui.add_space(6.);
                    ui.strong("Notes / transcription");
                    ui.label(notes);
                }
                ui.collapsing("Technical record details",|ui|{
                    ui.monospace(source.id.to_string());
                    if ui.button("Copy record ID").clicked(){ui.ctx().copy_text(source.id.to_string());}
                });
                if tracked_action(ui, "Edit source").clicked() && self.source_edit.is_none() {
                    self.source_edit = Some(SourceEdit::new(Some(source.clone())));
                }
                if tracked_action(ui, "New source from bibliography").clicked() && self.source_edit.is_none() {
                    self.source_edit = Some(SourceEdit::from_bibliography(&source));
                }
                ui.separator();
                ui.heading("Citations");
                match app.list_citations_for_source(&id) {
                    Ok(citations) => {
                        for c in citations {
                            ui.group(|ui| {
                                match app.get_event(&c.event_id) {
                                    Ok(event) => {
                                        let name = self.people.iter().find(|p| p.id == event.person_id)
                                            .map(|p| p.display_name()).unwrap_or_else(|| event.person_id.to_string());
                                        let name = match &event.partner_id {
                                            Some(partner) => format!("{} and {}", name, self.people.iter().find(|p| &p.id == partner).map(|p| p.display_name()).unwrap_or_else(|| partner.to_string())),
                                            None => name,
                                        };
                                        let name = if let Some(parent) = &event.additional_parent_id { format!("{} and {}",name,self.people.iter().find(|p| &p.id == parent).map(|p|p.display_name()).unwrap_or_else(||parent.to_string())) } else { name };
                                        ui.label(format!("{} — {}", name, event.event_type));
                                    }
                                    Err(e) => { ui.colored_label(egui::Color32::RED, e.to_string()); }
                                }
                                ui.label(format!("Location: {} | {}", c.page.as_deref().unwrap_or("not recorded"), c.confidence));
                                if let Some(notes) = &c.notes { ui.label(notes); }
                                if ui.button("Edit citation").clicked() && self.citation_edit.is_none() {
                                    self.citation_edit = Some(CitationEdit::new(c.event_id.clone(), Some(c)));
                                }
                            });
                        }
                    }
                    Err(e) => { ui.colored_label(egui::Color32::RED, e.to_string()); }
                }
                ui.separator();
                ui.heading("Original documents");
                if ui.button("Manage source media").clicked(){self.media_library.scope(MediaEntityType::Source,id.as_str());self.current_tab=Tab::Media;}
                ui.label("Preserved originals are copied into the database and verified. External references are not preserved copies.");
                if ui.button("Preserve original file").clicked() && self.original_import.is_none() {
                    self.original_import = Some(OriginalImport { source_id:id.clone(), title:String::new(), path:String::new(), kind:MediaType::Document });
                }
                match (app.list_media_for_source(&id), app.list_original_info()) {
                    (Ok(media), Ok(originals)) => for m in media {
                        ui.group(|ui| {
                            ui.label(&m.title);
                            if let Some(info) = originals.iter().find(|o| o.media_id == m.id) {
                                ui.label(format!("{} — {} bytes", info.filename, info.size_bytes));
                                ui.label(format!("SHA-256: {}", info.sha256));
                                if ui.button("Extract verified original").clicked() && self.original_export.is_none() {
                                    self.original_export = Some((m.id.clone(), String::new()));
                                }
                            } else {
                                ui.label("External reference only");
                                if let Some(path) = &m.path { ui.label(path); }
                                if let Some(url) = &m.url { ui.label(url); }
                            }
                        });
                    },
                    (Err(e), _) | (_, Err(e)) => { ui.colored_label(egui::Color32::RED, e.to_string()); }
                }
            });
        });
    }

    fn inspect_place(&mut self, id: &PlaceId) {
        let Some(app) = &self.app else { return };
        match place_usage::Usage::capture(app, id) {
            Ok(usage) => self.place_usage = Some(usage),
            Err(error) => self.status_msg = error.to_string(),
        }
    }

    fn tab_place_merge_review(&mut self, root: &mut egui::Ui) {
        let Some(review) = self.place_merge_review.as_ref() else {
            return;
        };
        let mut acknowledged = self.place_merge_acknowledged;
        let mut commit = false;
        let mut cancel = false;
        egui::CentralPanel::default().show_inside(root, |ui| {
            ui.heading("Review locality consolidation");
            ui.label("Matching metadata is not proof of identity. Confirm only if these are the same historical locality.");
            ui.label(format!("Remove duplicate: {} ({})", review.source.name, review.source.id));
            ui.label(format!("Retain locality: {} ({})", review.target.name, review.target.id));
            ui.label(format!("Parent: {} | Coordinates: {:?}, {:?}", review.target.parent_id.as_ref().map(ToString::to_string).unwrap_or_else(|| "None recorded".into()), review.target.latitude, review.target.longitude));
            ui.label("Events, children, and sourced jurisdiction assertions retain their identities and evidence; only the locality reference changes.");
            egui::ScrollArea::vertical().max_height((ui.available_height() - 120.0).max(80.0)).show(ui, |ui| {
                ui.heading(format!("Events to reassign ({})", review.events.len()));
                for event in &review.events {
                    ui.label(format!("{} | {} | {}", event.event_type, self.person_label(&event.person_id), event.id));
                }
                ui.heading(format!("Child localities ({})", review.children.len()));
                for place in &review.children { ui.label(format!("{} ({})", place.name, place.id)); }
                ui.heading(format!("Locality assertions to reassign ({})", review.locality_assertions.len()));
                for record in &review.locality_assertions { ui.label(format!("{} | {} | {}",record.description(),record.recorded_period(),record.provenance)); }
                ui.heading(format!("Existing assertions at retained locality ({})", review.target_locality_assertions.len()));
                for record in &review.target_locality_assertions { ui.label(format!("{} | {} | {}",record.description(),record.recorded_period(),record.provenance)); }
                ui.heading(format!("Sourced jurisdictions ({})", review.jurisdictions.len()));
                for record in &review.jurisdictions {
                    ui.label(format!("{} | {} | {} | {}", record.name, record.category, record.provenance, record.id));
                }
            });
            tracked_control(ui.checkbox(&mut acknowledged, "I reviewed these references and confirmed that the two locality identities are duplicates."), "place-merge:ack").on_hover_text("A verified recovery point is required for file-backed libraries.");
            ui.horizontal_wrapped(|ui| {
                commit = tracked_control(ui.add_enabled(acknowledged, egui::Button::new("Consolidate with recovery")), "place-merge:commit").clicked();
                cancel = tracked_control(ui.button("Cancel"), "place-merge:cancel").clicked();
            });
        });
        self.place_merge_acknowledged = acknowledged;
        if cancel || commit {
            let review = self
                .place_merge_review
                .take()
                .expect("active locality review");
            self.place_merge_acknowledged = false;
            if commit && !cancel {
                match self
                    .app
                    .as_ref()
                    .expect("open library")
                    .commit_place_merge(&review)
                {
                    Ok(place) => {
                        self.status_msg =
                            "Duplicate locality consolidated; recovery protected.".into();
                        self.inspect_place(&place.id);
                        self.refresh_selected_person();
                    }
                    Err(error) => self.status_msg = error.to_string(),
                }
            }
        }
    }

    fn tab_place_usage(&mut self, root: &mut egui::Ui) {
        let mut merge = None;
        let mut next = None;
        let mut event = None;
        let mut back = false;
        let mut similar = false;
        let editing = self.has_open_editor();
        let Some(usage) = self.place_usage.as_ref() else {
            return;
        };
        let Some(app) = self.app.as_ref() else { return };
        let current = usage.current(app);
        let mut jurisdiction_editor = std::mem::take(&mut self.place_jurisdiction_editor);
        let mut locality_editor = std::mem::take(&mut self.locality_editor);
        egui::CentralPanel::default().show_inside(root, |ui| {
            ui.horizontal_wrapped(|ui| {
                back = tracked_control(ui.add_enabled(!jurisdiction_editor.has_draft() && !locality_editor.has_draft(), egui::Button::new("All places")), "place-usage:back").clicked();
                ui.heading(&usage.place.name);
                similar = tracked_control(ui.add_enabled(!editing && !jurisdiction_editor.has_draft() && !locality_editor.has_draft(), egui::Button::new("Find similar names")), "place-usage:similar").clicked();
                if tracked_control(ui.button("Refresh"), "place-usage:refresh").clicked() {
                    next = Some(usage.place.id.clone());
                }
            });
            ui.label(format!("Exact place ID: {}", usage.place.id));
            if !current {
                ui.label("This inspection is stale. Refresh before opening an event.");
            }
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.heading("Recorded hierarchy");
                if let Some(parent) = &usage.parent {
                    if tracked_control(ui.add_enabled(current && !jurisdiction_editor.has_draft() && !locality_editor.has_draft(), egui::Button::new(format!("Parent: {}", parent.name))), "place-usage:parent").clicked() {
                        next = Some(parent.id.clone());
                    }
                } else if usage.place.parent_id.is_none() {
                    ui.label("No parent locality recorded.");
                } else {
                    ui.label("Recorded parent locality is missing.");
                }
                ui.label(format!("{} immediate child localities", usage.children.len()));
                for child in &usage.children {
                    ui.push_id(child.id.as_str(), |ui| {
                        if tracked_control(ui.add_enabled(current && !jurisdiction_editor.has_draft() && !locality_editor.has_draft(), egui::Button::new(&child.name)), &format!("place-usage:child:{}", child.id)).on_hover_text(child.id.as_str()).clicked() {
                            next = Some(child.id.clone());
                        }
                    });
                }
                ui.separator();
                if !usage.duplicates.is_empty() {
                    ui.heading("Potential exact-metadata duplicates");
                    ui.small("Review identity before consolidation. No automatic merge.");
                    for target in &usage.duplicates {
                        if tracked_control(ui.add_enabled(current && !editing && self.backup_job.is_none(), egui::Button::new(format!("Review keeping {} ({})", target.name, target.id))), &format!("place-usage:merge:{}", target.id)).clicked() {
                            merge = Some(target.id.clone());
                        }
                    }
                    ui.separator();
                }
                if current && !locality_editor.has_draft() {
                    jurisdiction_editor.show(ui, app, &usage.place, &usage.jurisdictions, tracked_control);
                } else if jurisdiction_editor.has_draft() {
                    ui.label("Refresh the locality inspection to continue the retained jurisdiction draft.");
                }
                ui.separator();
                locality_editor.show(ui, app, &usage.place, &usage.locality_assertions, current, !editing && !jurisdiction_editor.has_draft());
                ui.separator();
                ui.heading(format!("Recorded events ({})", usage.events.len()));
                ui.small("Only events explicitly assigned to this locality. Child localities are not included.");
                if usage.events.is_empty() {
                    ui.label("No events recorded at this exact locality.");
                }
                for record in &usage.events {
                    ui.push_id(record.id.as_str(), |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(format!("{} | {} | {}", record.event_type, record.date.as_ref().map(ToString::to_string).unwrap_or_else(|| "Undated".into()), self.person_label(&record.person_id)));
                            if let Some(partner) = &record.partner_id {
                                ui.label(format!("Partner: {}", self.person_label(partner)));
                            }
                            if let Some(parent) = &record.additional_parent_id {
                                ui.label(format!("Additional parent: {}", self.person_label(parent)));
                            }
                            if tracked_control(ui.add_enabled(current && !editing && !jurisdiction_editor.has_draft() && !locality_editor.has_draft(), egui::Button::new("Open event")), &format!("place-usage:event:{}", record.id)).clicked() {
                                event = Some(record.id.clone());
                            }
                        });
                        historical_jurisdiction::show_event_candidates(ui, record, &usage.jurisdictions);
                    });
                }
            });
        });
        self.place_jurisdiction_editor = jurisdiction_editor;
        self.locality_editor = locality_editor;
        if similar {
            self.place_filter = usage.place.name.clone();
            self.place_name_only = true;
            self.place_usage = None;
        } else if let Some(target) = merge {
            if self.place_jurisdiction_editor.has_draft() || self.locality_editor.has_draft() {
                return;
            }
            match app.review_place_merge(&usage.place.id, &target) {
                Ok(review) => {
                    self.place_merge_review = Some(review);
                    self.place_merge_acknowledged = false;
                }
                Err(error) => self.status_msg = error.to_string(),
            }
        } else if back {
            self.place_usage = None;
        } else if let Some(id) = next {
            self.inspect_place(&id);
        } else if let Some(id) = event {
            // Resolve again against storage: never open an editor for a moved or
            // removed event based on a retained list row.
            match app.database().get_event(&id) {
                Ok(record)
                    if usage.current(app) && record.place_id.as_ref() == Some(&usage.place.id) =>
                {
                    self.navigate_fulltext(fulltext_workspace::Action::Event(record));
                }
                _ => {
                    self.status_msg =
                        "Place usage changed. Refresh before opening the event.".into()
                }
            }
        } else if current && !usage.current(app) {
            let id = usage.place.id.clone();
            self.inspect_place(&id);
        }
    }

    fn tab_places(&mut self, root: &mut egui::Ui) {
        if self.place_usage.is_some() {
            self.tab_place_usage(root);
            return;
        }
        let mut inspect = None;
        let editing = self.has_open_editor();
        egui::CentralPanel::default().show_inside(root, |ui| {
            ui.heading("Historical places");
            ui.horizontal_wrapped(|ui| {
                tracked_control(ui.add(egui::TextEdit::singleline(&mut self.place_filter).hint_text("Place, hierarchy, alias: name, jurisdiction: name, id: UUID")), "place:search");
                if ui.button("Clear").clicked() { self.place_filter.clear(); self.place_name_only = false; }
                tracked_control(ui.checkbox(&mut self.place_name_only, "Similar recorded name"), "place:name-only");
                if ui.add_enabled(!editing, egui::Button::new("Add place")).clicked() {
                    self.place_edit = Some(PlaceEdit::new(None));
                }
            });
            ui.small("Search ignores case, punctuation and spacing. Use alias: name or jurisdiction: name; append @ YYYY-MM-DD to filter recorded dates. Incomplete alias bounds remain possible matches, not proof of identity.");
            let Some(app) = &self.app else { return };
            if let Err(e) = self.place_directory.refresh(app) {
                ui.colored_label(egui::Color32::RED, e.to_string());
                return;
            }
            self.place_directory.filter(&self.place_filter, self.place_name_only);
            let directory = &self.place_directory;
            if let Some(error) = &directory.query_error { ui.colored_label(egui::Color32::RED, error); }
            ui.label(format!("{} of {} recorded places", directory.filtered.len(), directory.entries.len()));
            egui::ScrollArea::vertical().auto_shrink([false,false]).show_rows(ui, 28.0, directory.filtered.len(), |ui, visible| {
                for &index in &directory.filtered[visible] {
                    let entry = &directory.entries[index];
                    let place = &entry.place;
                    ui.push_id(place.id.as_str(), |ui| {
                        ui.allocate_ui_with_layout(egui::vec2(ui.available_width(),28.0),egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            if ui.add_enabled(!editing, egui::Button::new("Edit")).clicked() {
                                self.place_edit = Some(PlaceEdit::new(Some(place.clone())));
                            }
                            if tracked_control(ui.add_enabled(!editing, egui::Button::new("Inspect")), &format!("place:inspect:{}", place.id)).clicked() {
                                inspect = Some(place.id.clone());
                            }
                            let coordinates = match (place.latitude,place.longitude) {
                                (Some(lat),Some(lon)) => format!(" | {lat}, {lon}"),
                                _ => String::new(),
                            };
                            let matched = entry.jurisdiction_matches(&self.place_filter);
                            let aliases = entry.alias_matches(&self.place_filter);
                            let date = place_directory::evidence_query(&self.place_filter).ok().flatten().and_then(|q| q.date);
                            let evidence = if !aliases.is_empty() {
                                if let Some(date) = date {
                                    let unknown = aliases.iter().filter(|r| r.date_coverage(date) == kinforge_core::models::LocalityDateCoverage::UnknownBounds).count();
                                    format!(" | {} within bounds; {} possible (incomplete bounds)", aliases.len() - unknown, unknown)
                                } else {
                                    format!(" | {} recorded name assertion(s)", aliases.len())
                                }
                            } else if matched.is_empty() {
                                String::new()
                            } else {
                                format!(" | {} jurisdiction assertion(s)", matched.len())
                            };
                            let mut detail = format!("{}\nExact place ID: {}", entry.label, place.id);
                            for record in aliases {
                                detail.push_str(&format!("\n{} | {}\nSource: {}",record.description(),record.recorded_period(),record.provenance));
                                if let Some(date) = date { detail.push_str(&format!("\n{}", record.date_coverage(date).label())); }
                            }
                            for record in matched {
                                detail.push_str(&format!("\n{} ({}; {} to {})\nSource: {}", record.name, record.category, record.from, record.to, record.provenance));
                            }
                            ui.add(egui::Label::new(format!("{}{coordinates}{evidence}",entry.label)).truncate())
                                .on_hover_text(detail);
                        });
                    });
                }
            });
        });
        if let Some(id) = inspect {
            self.inspect_place(&id);
        }
    }

    fn place_window(&mut self, ctx: &egui::Context) {
        if let Some(mut edit) = self.place_edit.take() {
            let mut open = true;
            let mut save = false;
            let mut cancel = false;
            egui::Window::new("Place details")
                .open(&mut open)
                .show(ctx, |ui| {
                    ui.label("Historical place name");
                    ui.text_edit_singleline(&mut edit.draft.name);
                    ui.label("Latitude (optional)");
                    ui.text_edit_singleline(&mut edit.lat);
                    ui.label("Longitude (optional)");
                    ui.text_edit_singleline(&mut edit.lon);
                    if let Some(app) = &self.app {
                        match app.list_places() {
                            Ok(places) => {
                                let label = edit
                                    .draft
                                    .parent_id
                                    .as_ref()
                                    .map(|id| place_label(&places, id))
                                    .unwrap_or_else(|| "No parent place".into());
                                egui::ComboBox::from_id_salt("parent_place")
                                    .selected_text(label)
                                    .show_ui(ui, |ui| {
                                        ui.selectable_value(
                                            &mut edit.draft.parent_id,
                                            None,
                                            "No parent place",
                                        );
                                        for p in &places {
                                            if p.id != edit.draft.id {
                                                ui.selectable_value(
                                                    &mut edit.draft.parent_id,
                                                    Some(p.id.clone()),
                                                    place_label(&places, &p.id),
                                                );
                                            }
                                        }
                                    });
                            }
                            Err(e) => {
                                ui.colored_label(egui::Color32::RED, e.to_string());
                            }
                        }
                    }
                    ui.horizontal(|ui| {
                        save = tracked_action(ui, "Save place").clicked();
                        cancel = ui.button("Cancel").clicked();
                    });
                });
            if save {
                let result = edit.updated().and_then(|draft| {
                    let app = self.app.as_ref().ok_or("No open database")?;
                    match &edit.original {
                        Some(original) => app.update_place_checked(original, draft),
                        None => app.add_place(
                            &draft.name,
                            draft.latitude,
                            draft.longitude,
                            draft.parent_id,
                        ),
                    }
                    .map_err(|e| e.to_string())
                });
                match result {
                    Ok(_) => {
                        self.status_msg = "Place saved.".into();
                        self.refresh_selected_person();
                    }
                    Err(e) => {
                        self.status_msg = e;
                        self.place_edit = Some(edit);
                    }
                }
            } else if open && !cancel {
                self.place_edit = Some(edit);
            }
        }
    }

    fn tab_evidence(&mut self, root: &mut egui::Ui) {
        egui::CentralPanel::default().show_inside(root,|ui|{
            ui.heading("Competing evidence and claims");
            ui.horizontal_wrapped(|ui| {
                ui.checkbox(&mut self.claim_person_only, "Selected person only");
                if self.claim_person_only {
                    ui.label(self.selected_person_id.as_ref().map(|id| self.person_label(id)).unwrap_or_else(|| "No person selected".into()));
                }
            });
            ui.label("Keep each source's assertion separate. An assessment never changes the family tree automatically.");
            ui.horizontal(|ui|{
                ui.label("Search evidence, provenance, people and sources");
                ui.text_edit_singleline(&mut self.claim_filter);
                if tracked_action(ui, "New claim").clicked() && self.claim_edit.is_none() {
                    match (self.people.first(),self.sources.first()) {
                        (Some(p),Some(s))=>{
                            let person=self.selected_person_id.clone().unwrap_or_else(||p.id.clone());
                            let source=self.selected_source.clone().unwrap_or_else(||s.id.clone());
                            self.claim_edit=Some((None,EvidenceClaim::new(person,source)));
                        }
                        _=>self.status_msg="Create at least one person and source before entering a claim.".into(),
                    }
                }
            });
            let Some(app)=&self.app else{return};
            let claims=match app.list_claims() {Ok(v)=>v,Err(e)=>{ui.colored_label(egui::Color32::RED,e.to_string());return}};
            ui.horizontal(|ui|{
                if ui.button("Research cases").clicked(){self.proof_workspace.open();}
                ui.selectable_value(&mut self.evidence_compare,false,"All assertions");
                tracked_control(ui.selectable_value(&mut self.evidence_compare,true,"Compare evidence"),"Compare evidence");
            });
            if self.evidence_compare{
                if self.claim_person_only&&self.selected_person_id.is_none(){ui.label("Select an individual first.");return;}
                let person=if self.claim_person_only{self.selected_person_id.as_ref()}else{None};
                match self.evidence_studio.show(ui,&claims,&self.people,&self.sources,person,&self.claim_filter){
                    Some(evidence_studio::Action::Review(id)) if self.claim_edit.is_none()=>{
                        if let Some(c)=claims.iter().find(|c|c.id==id){self.claim_edit=Some((Some(c.clone()),c.clone()));}
                    }
                    Some(evidence_studio::Action::Source(id)) if self.source_edit.is_none()=>{
                        if let Some(s)=self.sources.iter().find(|s|s.id==id){self.source_edit=Some(SourceEdit::new(Some(s.clone())));self.current_tab=Tab::Sources;}
                    }
                    Some(evidence_studio::Action::Documents(id))=>{self.media_library.scope(MediaEntityType::Source,id.as_str());self.current_tab=Tab::Media;}
                    Some(evidence_studio::Action::CompareDocuments(left,right))=>{self.media_library.compare_originals(left,right);}
                    Some(evidence_studio::Action::ProofCase(person,question))=>{self.proof_workspace.for_question(app,person,question);}
                    Some(evidence_studio::Action::ResearchTask(task)) if self.task_edit.is_none()=>{self.task_edit=Some((None,task));self.current_tab=Tab::Tasks;}
                    _=>{}
                }
                return;
            }
            let query=&self.claim_filter;
            egui::ScrollArea::vertical().show(ui,|ui|{
                for c in &claims {
                    if self.claim_person_only && self.selected_person_id.as_ref() != Some(&c.person_id) { continue; }
                    if !evidence_studio::claim_matches(c,&self.people,&self.sources,query) {continue;}
                    ui.group(|ui|{
                        let person=self.people.iter().find(|p|p.id==c.person_id).map(|p|p.display_name()).unwrap_or_else(||c.person_id.to_string());
                        let source=self.sources.iter().find(|s|s.id==c.source_id).map(|s|s.title.clone()).unwrap_or_else(||c.source_id.to_string());
                        ui.strong(format!("{} — {}: {}",person,c.field,c.proposed_value));
                        ui.horizontal_wrapped(|ui| {
                            if ui.link(&source).clicked() && self.source_edit.is_none() {
                                if let Some(record) = self.sources.iter().find(|s| s.id == c.source_id) {
                                    self.source_edit = Some(SourceEdit::new(Some(record.clone())));
                                    self.current_tab = Tab::Sources;
                                }
                            }
                            ui.label(c.locator.as_deref().unwrap_or("No locator"));
                            if tracked_control(ui.small_button("Source documents"), &format!("claim-documents:{}", c.id)).clicked() {
                                self.media_library.scope(MediaEntityType::Source, c.source_id.as_str());
                                self.current_tab = Tab::Media;
                            }
                        });
                        ui.label(format!("Source: {} · Information: {} · Evidence: {} · Assessment: {}",c.source_kind,c.information_kind,c.evidence_kind,c.status));
                        if let Some(text)=&c.transcription {ui.label(format!("Original wording: {text}"));}
                        if let Some(text)=&c.translation {ui.label(format!("Translation: {text}"));}
                        if let Some(text)=&c.translation_notes {ui.label(format!("Translation provenance: {text}"));}
                        if let Some(text)=&c.rationale {ui.label(format!("Reasoning: {text}"));}
                        let conflict=claims.iter().any(|other|other.id!=c.id && other.person_id==c.person_id
                            && other.field.trim().eq_ignore_ascii_case(c.field.trim())
                            && !other.proposed_value.trim().eq_ignore_ascii_case(c.proposed_value.trim()));
                        if conflict {ui.colored_label(crate::desktop_style::tone(ui,[250,216,110],[125,67,8]),"Competing recorded value — compare sources");}
                        if tracked_action(ui, "Review / edit claim").clicked() && self.claim_edit.is_none() {
                            self.claim_edit=Some((Some(c.clone()),c.clone()));
                        }
                    });
                }
            });
        });
    }

    fn claim_window(&mut self, ctx: &egui::Context) {
        if let Some((original, mut draft)) = self.claim_edit.take() {
            let mut open = true;
            let mut save = false;
            let mut cancel = false;
            egui::Window::new("Evidence claim").open(&mut open).resizable(true).show(ctx,|ui|{
                egui::ScrollArea::vertical().max_height((ctx.content_rect().height()-190.0).clamp(120.0,350.0)).show(ui,|ui|{
                    ui.add_enabled_ui(original.is_none(),|ui|{
                        egui::ComboBox::from_id_salt("claim_person").selected_text(self.person_label(&draft.person_id)).show_ui(ui,|ui|{
                            for p in &self.people {ui.selectable_value(&mut draft.person_id,p.id.clone(),p.display_name());}
                        });
                        let label=self.sources.iter().find(|s|s.id==draft.source_id).map(|s|s.title.clone()).unwrap_or_else(||draft.source_id.to_string());
                        egui::ComboBox::from_id_salt("claim_source").selected_text(label).show_ui(ui,|ui|{
                            for s in &self.sources {ui.selectable_value(&mut draft.source_id,s.id.clone(),&s.title);}
                        });
                    });
                    ui.label("Field (e.g. Mother, Birth date)");tracked_control(ui.text_edit_singleline(&mut draft.field), "claim:field");
                    ui.label("Proposed value");tracked_control(ui.text_edit_singleline(&mut draft.proposed_value), "claim:value");
                    edit_optional(ui,"Page / entry / image locator",&mut draft.locator,false);
                    edit_optional(ui,"Diplomatic transcription",&mut draft.transcription,true);
                    ui.collapsing("Translation and provenance", |ui| {
                        edit_optional(ui,"Translation (separate from original wording)",&mut draft.translation,true);
                        edit_optional(ui,"Translation provenance / language / uncertainties",&mut draft.translation_notes,true);
                    });
                    macro_rules! chooser {($id:literal,$label:literal,$field:ident,$($v:expr),+) => {{
                        ui.label($label);
                        egui::ComboBox::from_id_salt($id).selected_text(draft.$field.to_string()).show_ui(ui,|ui|{
                            $(ui.selectable_value(&mut draft.$field,$v,$v.to_string());)+
                        });
                    }}}
                    chooser!("claim_source_kind","Source classification",source_kind,SourceKind::Unknown,SourceKind::Original,SourceKind::Derivative,SourceKind::Authored);
                    chooser!("claim_info_kind","Information classification",information_kind,InformationKind::Unknown,InformationKind::Primary,InformationKind::Secondary);
                    chooser!("claim_evidence_kind","Evidence classification",evidence_kind,EvidenceKind::Unknown,EvidenceKind::Direct,EvidenceKind::Indirect,EvidenceKind::Negative);
                    chooser!("claim_status","Assessment",status,ClaimStatus::Unresolved,ClaimStatus::Supported,ClaimStatus::Rejected);
                    edit_optional(ui,"Reasoning / comparison of evidence",&mut draft.rationale,true);
                });
                // Keep commit and cancel controls outside the scrolling form.
                ui.horizontal(|ui|{save=tracked_action(ui,"Save claim").clicked();cancel=tracked_control(ui.button("Cancel"),"claim:cancel").clicked();});
            });
            if save {
                let result = self.app.as_ref().map(|a| match &original {
                    Some(before) => a.update_claim_checked(before, draft.clone()),
                    None => a.create_claim(draft.clone()),
                });
                match result {
                    Some(Ok(_)) => {
                        self.status_msg = "Evidence claim saved; tree unchanged.".into();
                        self.profile_research.invalidate();
                        if let Some(app) = &self.app {
                            self.media_library.refresh_research(app);
                        }
                        self.dashboard.invalidate();
                    }
                    Some(Err(e)) => {
                        self.status_msg = e.to_string();
                        self.claim_edit = Some((original, draft));
                    }
                    None => {}
                }
            } else if open && !cancel {
                self.claim_edit = Some((original, draft));
            }
        }
    }

    fn tab_tasks(&mut self, root: &mut egui::Ui) {
        egui::CentralPanel::default().show_inside(root, |ui| {
            ui.heading("Research tasks");
            ui.horizontal_wrapped(|ui| {
                ui.checkbox(&mut self.task_person_only, "Selected person only");
                if self.task_person_only {
                    ui.label(
                        self.selected_person_id
                            .as_ref()
                            .map(|id| self.person_label(id))
                            .unwrap_or_else(|| "No person selected".into()),
                    );
                }
            });
            if tracked_action(ui, "Add research task").clicked() && self.task_edit.is_none() {
                let mut task = Task::new("");
                task.person_id = self.selected_person_id.clone();
                self.task_edit = Some((None, task));
            }
            let Some(app) = &self.app else { return };
            match app.list_tasks() {
                Ok(tasks) => {
                    egui::ScrollArea::vertical()
                        .show(ui, |ui| {
                            for task in tasks {
                                if self.task_person_only
                                    && (self.selected_person_id.is_none()
                                        || task.person_id != self.selected_person_id)
                                {
                                    continue;
                                }
                                ui.group(|ui| {
                                    tracked_control(
                                        ui.strong(&task.description),
                                        &format!("task-row:{}", task.id),
                                    );
                                    ui.label(format!(
                                        "{} priority | {}",
                                        task.priority, task.status
                                    ));
                                    if let Some(id) = &task.person_id {
                                        ui.label(self.person_label(id));
                                    }
                                    if let Some(notes) = &task.notes {
                                        ui.label(notes);
                                    }
                                    if tracked_action(ui, "Edit task").clicked()
                                        && self.task_edit.is_none()
                                    {
                                        self.task_edit = Some((Some(task.clone()), task));
                                    }
                                });
                            }
                        })
                        .inner
                }
                Err(e) => {
                    ui.colored_label(egui::Color32::RED, e.to_string());
                }
            }
        });
    }

    fn evidence_windows(&mut self, ctx: &egui::Context) {
        if let Some(mut edit) = self.source_edit.take() {
            let mut open = true;
            let mut save = false;
            let mut cancel = false;
            egui::Window::new("Source details")
                .open(&mut open)
                .show(ctx, |ui| {
                    use kinforge_core::models::source_template::SourceTemplate;
                    if edit.original.is_none() {
                        ui.horizontal_wrapped(|ui| {
                            ui.label("Source drafting template");
                            let response = egui::ComboBox::from_id_salt("source_draft_template")
                                .selected_text(edit.template.map(SourceTemplate::label).unwrap_or("Freeform"))
                                .show_ui(ui,|ui| {
                                    ui.selectable_value(&mut edit.template,None,"Freeform");
                                    for template in SourceTemplate::ALL {
                                        tracked_control(ui.selectable_value(&mut edit.template,Some(template),template.label()), &format!("source-template:{}",template.key()));
                                    }
                                });
                            tracked_control(response.response,"source-template:open");
                        });
                        if let Some(template) = edit.template {
                            let guidance = template.guidance();
                            ui.small("Template field guidance").on_hover_text(format!(
                                "Title: {}\nAuthor: {}\nPublication: {}\nRepository: {}",
                                guidance[0], guidance[1], guidance[2], guidance[3]
                            ));
                        }
                    }
                    ui.label("Title");
                    tracked_control(
                        ui.text_edit_singleline(&mut edit.draft.title),
                        "source:title",
                    );
                    edit_optional(ui, "Author", &mut edit.draft.author, false);
                    edit_optional(ui, "Publication", &mut edit.draft.publication, false);
                    ui.label("Year (optional)");
                    tracked_control(ui.text_edit_singleline(&mut edit.year_text), "source:year");
                    ui.small("Preserve the recorded repository name, address, contact details and original wording.");
                    edit_optional(ui, "Repository", &mut edit.draft.repository, true);
                    if let Some(app) = &self.app {
                        repository_identity::edit_holdings(ui,app,&mut edit.draft);
                    }

                    edit_optional(
                        ui,
                        "Notes / diplomatic transcription",
                        &mut edit.draft.notes,
                        true,
                    );
                    ui.horizontal(|ui| {
                        save = tracked_action(ui, "Save source").clicked();
                        cancel = tracked_control(ui.button("Cancel"), "source:cancel").clicked();
                    });
                });
            if save {
                let result = edit.updated().and_then(|draft| {
                    let app = self.app.as_ref().ok_or("No open database")?;
                    match &edit.original {
                        Some(original) => app.update_source_checked(original, draft),
                        None => app.add_source_record(draft),
                    }
                    .map_err(|e| e.to_string())
                });
                match result {
                    Ok(source) => {
                        self.selected_source = Some(source.id);
                        self.repository_filter = None;
                        self.repository_identity_filter = None;
                        self.refresh_sources();
                        self.status_msg = "Source saved.".into();
                    }
                    Err(e) => {
                        self.status_msg = e;
                        self.source_edit = Some(edit);
                    }
                }
            } else if open && !cancel {
                self.source_edit = Some(edit);
            }
        }

        if let Some(event_id) = self.citation_event.clone() {
            let mut open = true;
            egui::Window::new("Event citations")
                .open(&mut open)
                .show(ctx, |ui| {
                    let Some(app) = &self.app else { return };
                    match app.get_event(&event_id) {
                        Ok(event) => {
                            let mut names = self.person_label(&event.person_id);
                            for participant in event
                                .partner_id
                                .iter()
                                .chain(event.additional_parent_id.iter())
                            {
                                names.push_str(&format!(" and {}", self.person_label(participant)));
                            }
                            ui.label(format!("{} — {}", names, event.event_type));
                        }
                        Err(e) => {
                            ui.colored_label(egui::Color32::RED, e.to_string());
                            return;
                        }
                    }
                    if ui.button("Add citation").clicked() && self.citation_edit.is_none() {
                        self.citation_edit = Some(CitationEdit::new(event_id.clone(), None));
                    }
                    match app.list_citations_for_event(&event_id) {
                        Ok(citations) => {
                            for c in citations {
                                ui.group(|ui| {
                                    let title = app
                                        .get_source(&c.source_id)
                                        .map(|s| s.title)
                                        .unwrap_or_else(|e| e.to_string());
                                    ui.strong(title);
                                    ui.horizontal_wrapped(|ui| {
                                        ui.small(c.id.to_string());
                                        if ui.button("Copy citation ID").clicked() {
                                            ui.ctx().copy_text(c.id.to_string());
                                        }
                                    });
                                    ui.label(format!(
                                        "{} | {}",
                                        c.page.as_deref().unwrap_or("No location"),
                                        c.confidence
                                    ));
                                    if let Some(notes) = &c.notes {
                                        ui.label(notes);
                                    }
                                    if ui.button("Edit citation").clicked()
                                        && self.citation_edit.is_none()
                                    {
                                        self.citation_edit =
                                            Some(CitationEdit::new(event_id.clone(), Some(c)));
                                    }
                                });
                            }
                        }
                        Err(e) => {
                            ui.colored_label(egui::Color32::RED, e.to_string());
                        }
                    }
                });
            if !open {
                self.citation_event = None;
            }
        }

        if let Some(mut edit) = self.citation_edit.take() {
            let mut open = true;
            let mut save = false;
            let mut cancel = false;
            egui::Window::new("Citation details")
                .default_width(540.0)
                .vscroll(true)
                .open(&mut open)
                .show(ctx, |ui| {
                    ui.label(format!("Event: {}", edit.event_id));
                    if edit.original.is_none() {
                        if let Some((template, destination)) = &edit.reuse {
                            ui.strong("Reuse reviewed citation");
                            ui.label(format!("From citation {}", template.id));
                            if let Some(app) = &self.app {
                                match app.get_event(&template.event_id) {
                                    Ok(event) => ui.label(format!("From: {} | {} | {}",
                                        self.person_label(&event.person_id), event.event_type,
                                        event.date.as_ref().map(ToString::to_string).unwrap_or_else(|| "Undated".into()))),
                                    Err(e) => ui.colored_label(egui::Color32::RED, e.to_string()),
                                };
                            }
                            ui.label(format!("To: {} | {} | {}", self.person_label(&destination.person_id),
                                destination.event_type, destination.date.as_ref().map(ToString::to_string).unwrap_or_else(|| "Undated".into())));
                            ui.small(format!("Destination event {}", destination.id));
                            ui.label("Review locator, transcription and destination-specific confidence before saving. The original remains unchanged.");
                            if tracked_action(ui, "Clear reuse").clicked() {
                                edit = CitationEdit::new(edit.event_id.clone(), None);
                            }
                        } else if let Some(picker) = &mut edit.picker {
                            ui.strong("Choose existing evidence");
                            let chosen = self.app.as_ref().and_then(|app| picker.ui(ui, app));
                            if let Some((citation, destination)) = chosen {
                                edit.apply_reuse(citation, destination);
                            } else if tracked_action(ui, "Cancel citation search").clicked() {
                                edit.picker = None;
                            }
                        } else {
                            if tracked_action(ui, "Find existing citation").clicked() {
                                match self.app.as_ref().ok_or_else(|| "No open database".to_owned()).and_then(|app| citation_picker::Picker::load(app, &edit.event_id).map_err(|e| e.to_string())) {
                                    Ok(picker) => { edit.picker = Some(picker); edit.reuse_error.clear(); }
                                    Err(e) => edit.reuse_error = e,
                                }
                            }
                            ui.horizontal(|ui| {
                                ui.label("Reuse citation UUID:");
                                if ui.text_edit_singleline(&mut edit.reuse_id).changed() {
                                    edit.reuse_error.clear();
                                }
                            });
                            if tracked_action(ui, "Review citation reuse").clicked() {
                                let id = edit.reuse_id.trim().to_owned();
                                edit.reuse_error = match self.app.as_ref().ok_or_else(|| "No open database".to_owned()).and_then(|app| edit.select_reuse(app, &id).map_err(|e| e.to_string())) {
                                    Ok(()) => String::new(),
                                    Err(e) => e,
                                };
                            }
                        }
                        if !edit.reuse_error.is_empty() {
                            ui.colored_label(egui::Color32::RED, &edit.reuse_error);
                        }
                    }
                    let source_label = self
                        .sources
                        .iter()
                        .find(|s| Some(&s.id) == edit.source_id.as_ref())
                        .map(|s| s.title.clone())
                        .unwrap_or_else(|| "Select a source".into());
                    ui.add_enabled_ui(edit.reuse.is_none(), |ui| {
                    egui::ComboBox::from_id_salt("citation_source")
                        .selected_text(source_label)
                        .show_ui(ui, |ui| {
                            for source in &self.sources {
                                ui.selectable_value(
                                    &mut edit.source_id,
                                    Some(source.id.clone()),
                                    &source.title,
                                );
                            }
                        });
                    });
                    edit_optional(ui, "Page / folio / entry", &mut edit.page, false);
                    egui::ComboBox::from_id_salt("citation_confidence")
                        .selected_text(edit.confidence.to_string())
                        .show_ui(ui, |ui| {
                            for value in [
                                ConfidenceLevel::Unreliable,
                                ConfidenceLevel::Questionable,
                                ConfidenceLevel::Secondary,
                                ConfidenceLevel::Primary,
                                ConfidenceLevel::Direct,
                            ] {
                                ui.selectable_value(
                                    &mut edit.confidence,
                                    value.clone(),
                                    value.to_string(),
                                );
                            }
                        });
                    edit_optional(
                        ui,
                        "Evidence notes / exact transcription",
                        &mut edit.notes,
                        true,
                    );
                    ui.horizontal(|ui| {
                        let ready = edit.picker.is_none() && edit.reuse_error.is_empty() && (edit.reuse_id.trim().is_empty() || edit.reuse.is_some());
                        ui.add_enabled_ui(ready, |ui| {
                            save = tracked_action(ui, "Save citation").clicked();
                        });
                        cancel = ui.button("Cancel").clicked();
                    });
                });
            if save {
                let result = (|| -> Result<Citation, String> {
                    let source_id = edit.source_id.clone().ok_or("Select a source")?;
                    let app = self.app.as_ref().ok_or("No open database")?;
                    if let Some(original) = &edit.original {
                        let mut draft = original.clone();
                        draft.source_id = source_id;
                        draft.page = edit.page.clone();
                        draft.confidence = edit.confidence.clone();
                        draft.notes = edit.notes.clone();
                        app.update_citation_checked(original, draft)
                    } else if let Some((template, destination)) = &edit.reuse {
                        app.reuse_citation_checked(
                            template,
                            destination,
                            edit.page.as_deref(),
                            edit.confidence.clone(),
                            edit.notes.as_deref(),
                        )
                    } else {
                        app.add_citation(
                            source_id,
                            edit.event_id.clone(),
                            edit.page.as_deref(),
                            edit.confidence.clone(),
                            edit.notes.as_deref(),
                        )
                    }
                    .map_err(|e| e.to_string())
                })();
                match result {
                    Ok(_) => self.status_msg = "Citation saved.".into(),
                    Err(e) => {
                        self.status_msg = e;
                        self.citation_edit = Some(edit);
                    }
                }
            } else if open && !cancel {
                self.citation_edit = Some(edit);
            }
        }

        if let Some(mut edit) = self.original_import.take() {
            let mut open = true;
            let mut save = false;
            let mut cancel = false;
            egui::Window::new("Preserve original document")
                .open(&mut open)
                .show(ctx, |ui| {
                    ui.label(format!(
                        "Source: {}",
                        self.sources
                            .iter()
                            .find(|s| s.id == edit.source_id)
                            .map(|s| s.title.clone())
                            .unwrap_or_else(|| edit.source_id.to_string())
                    ));
                    ui.label("Title");
                    ui.text_edit_singleline(&mut edit.title);
                    ui.label("Existing file path");
                    ui.text_edit_singleline(&mut edit.path);
                    ui.label(
                        "The original is copied, never moved or modified. Maximum 128 MiB per file.",
                    );
                    egui::ComboBox::from_id_salt("original_kind")
                        .selected_text(edit.kind.to_string())
                        .show_ui(ui, |ui| {
                            for kind in [
                                MediaType::Document,
                                MediaType::Photo,
                                MediaType::Audio,
                                MediaType::Video,
                                MediaType::Other,
                            ] {
                                ui.selectable_value(&mut edit.kind, kind.clone(), kind.to_string());
                            }
                        });
                    ui.horizontal(|ui| {
                        save = ui.button("Preserve").clicked();
                        cancel = ui.button("Cancel").clicked();
                    });
                });
            if save {
                let result = self
                    .app
                    .as_ref()
                    .ok_or_else(|| "No open database".to_string())
                    .and_then(|app| {
                        app.import_original(
                            &edit.title,
                            edit.kind.clone(),
                            std::path::Path::new(edit.path.trim()),
                            Some((MediaEntityType::Source, edit.source_id.as_str())),
                        )
                        .map_err(|e| e.to_string())
                    });
                match result {
                    Ok(_) => self.status_msg = "Original preserved and verified.".into(),
                    Err(e) => {
                        self.status_msg = e;
                        self.original_import = Some(edit);
                    }
                }
            } else if open && !cancel {
                self.original_import = Some(edit);
            }
        }

        if let Some((id, mut path)) = self.original_export.take() {
            let mut open = true;
            let mut save = false;
            let mut cancel = false;
            egui::Window::new("Extract verified original")
                .open(&mut open)
                .show(ctx, |ui| {
                    ui.label("New output file path (must not already exist)");
                    ui.text_edit_singleline(&mut path);
                    ui.horizontal(|ui| {
                        save = ui.button("Extract").clicked();
                        cancel = ui.button("Cancel").clicked();
                    });
                });
            if save {
                let result = self
                    .app
                    .as_ref()
                    .ok_or_else(|| "No open database".to_string())
                    .and_then(|app| {
                        app.extract_original(&id, std::path::Path::new(path.trim()))
                            .map_err(|e| e.to_string())
                    });
                match result {
                    Ok(()) => self.status_msg = "Verified original extracted.".into(),
                    Err(e) => {
                        self.status_msg = e;
                        self.original_export = Some((id, path));
                    }
                }
            } else if open && !cancel {
                self.original_export = Some((id, path));
            }
        }

        if let Some((original, mut draft)) = self.task_edit.take() {
            let mut open = true;
            let mut save = false;
            let mut cancel = false;
            egui::Window::new("Research task details")
                .open(&mut open)
                .show(ctx, |ui| {
                    ui.label("Description");
                    tracked_control(
                        ui.text_edit_singleline(&mut draft.description),
                        "task:description",
                    );
                    let person_label = draft
                        .person_id
                        .as_ref()
                        .map(|id| self.person_label(id))
                        .unwrap_or_else(|| "No person linked".into());
                    egui::ComboBox::from_id_salt("task_person")
                        .selected_text(person_label)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut draft.person_id, None, "No person linked");
                            for p in &self.people {
                                ui.selectable_value(
                                    &mut draft.person_id,
                                    Some(p.id.clone()),
                                    p.display_name(),
                                );
                            }
                        });
                    egui::ComboBox::from_id_salt("task_priority")
                        .selected_text(draft.priority.to_string())
                        .show_ui(ui, |ui| {
                            for value in
                                [TaskPriority::Low, TaskPriority::Medium, TaskPriority::High]
                            {
                                ui.selectable_value(
                                    &mut draft.priority,
                                    value.clone(),
                                    value.to_string(),
                                );
                            }
                        });
                    egui::ComboBox::from_id_salt("task_status")
                        .selected_text(draft.status.to_string())
                        .show_ui(ui, |ui| {
                            for value in [
                                TaskStatus::Pending,
                                TaskStatus::InProgress,
                                TaskStatus::Done,
                            ] {
                                ui.selectable_value(
                                    &mut draft.status,
                                    value.clone(),
                                    value.to_string(),
                                );
                            }
                        });
                    edit_optional(ui, "Research notes", &mut draft.notes, true);
                    ui.horizontal(|ui| {
                        save = tracked_action(ui, "Save task").clicked();
                        cancel = tracked_control(ui.button("Cancel"), "task:cancel").clicked();
                    });
                });
            if save {
                let result = self.app.as_ref().map(|app| match &original {
                    Some(before) => app.update_task_checked(before, draft.clone()),
                    None => app.create_task(draft.clone()),
                });
                match result {
                    Some(Ok(_)) => self.status_msg = "Research task saved.".into(),
                    Some(Err(e)) => {
                        self.status_msg = e.to_string();
                        self.task_edit = Some((original, draft));
                    }
                    None => {}
                }
            } else if open && !cancel {
                self.task_edit = Some((original, draft));
            }
        }
    }
}

// ── Reports tab ───────────────────────────────────────────────────────────────

impl KinforgeApp {
    fn tab_reports(&mut self, root: &mut egui::Ui) {
        egui::Panel::left("reports_controls")
            .resizable(false)
            .default_size(260.0)
            .show_inside(root, |ui| {
                ui.heading("Reports");
                ui.add_space(4.0);

                ui.label(egui::RichText::new("Person for reports").small());
                if self.report_person_id_str.is_empty() {
                    if let Some(id) = &self.selected_person_id {
                        self.report_person_id_str = id.as_str();
                    }
                }
                let selected = self
                    .people
                    .iter()
                    .find(|p| p.id.as_str() == self.report_person_id_str)
                    .map(Person::display_name)
                    .unwrap_or_else(|| "Choose a person".into());
                egui::ComboBox::from_id_salt("report_person")
                    .selected_text(selected)
                    .show_ui(ui, |ui| {
                        for person in &self.people {
                            ui.selectable_value(
                                &mut self.report_person_id_str,
                                person.id.as_str(),
                                person.display_name(),
                            );
                        }
                    });
                ui.label(egui::RichText::new("Generations:").small());
                ui.text_edit_singleline(&mut self.report_generations_str);
                ui.add_space(8.0);

                ui.label(egui::RichText::new("General").strong().small());
                if ui.button("  People List  ").clicked() {
                    self.run_report(|app| people_list_report(app.database()));
                }
                if tracked_action(ui, "Family integrity report").clicked() {
                    self.run_report(|app| {
                        kinforge_reports::family_integrity::family_integrity_report(app.database())
                    });
                }
                ui.add_space(4.0);

                ui.label(egui::RichText::new("Person-specific").strong().small());
                if ui.button("  Individual  ").clicked() {
                    self.run_person_report(|app, pid| individual_report(app.database(), pid));
                }
                if ui.button("  Ancestors (Ahnentafel)  ").clicked() {
                    let gens: u32 = self.report_generations_str.trim().parse().unwrap_or(4);
                    self.run_person_report(move |app, pid| {
                        ancestor_report(app.database(), pid, gens)
                    });
                }
                if ui.button("  Descendants  ").clicked() {
                    let gens: u32 = self.report_generations_str.trim().parse().unwrap_or(4);
                    self.run_person_report(move |app, pid| {
                        descendant_report(app.database(), pid, gens)
                    });
                }
                if ui.button("  Family Group Sheet  ").clicked() {
                    self.run_person_report(|app, pid| family_group_sheet(app.database(), pid));
                }

                ui.add_space(8.0);
                ui.separator();
                ui.label(egui::RichText::new("Search Notes").strong().small());
                ui.text_edit_singleline(&mut self.notes_search_query);
                if ui.button("  Search  ").clicked() {
                    self.run_notes_search();
                }

                if !self.notes_search_results.is_empty() {
                    ui.add_space(4.0);
                    ui.label(
                        egui::RichText::new(format!(
                            "{} result(s)",
                            self.notes_search_results.len()
                        ))
                        .small()
                        .color(desktop_style::tone(
                            ui,
                            [160, 171, 184],
                            [73, 91, 108],
                        )),
                    );
                    egui::ScrollArea::vertical()
                        .id_salt("notes_scroll")
                        .max_height(200.0)
                        .show(ui, |ui| {
                            for m in self.notes_search_results.clone().iter() {
                                let snippet = note_preview::note_preview(&m.notes);
                                ui.label(
                                    egui::RichText::new(format!(
                                        "[{}] {}\n\"{}\"",
                                        m.kind, m.label, snippet
                                    ))
                                    .small(),
                                );
                                ui.separator();
                            }
                        });
                }
            });

        egui::CentralPanel::default().show_inside(root, |ui| {
            ui.horizontal(|ui| {
                ui.heading("Report preview");
                if !self.report_output.is_empty() && ui.button("📋  Copy").clicked() {
                    ui.ctx().copy_text(self.report_output.clone());
                    self.status_msg = "Report copied to clipboard.".to_string();
                }
            });
            ui.collapsing("Printable family histories",|ui|{
                ui.label("Private genealogy export. Choose a new local HTML file; open it in your browser to print or save as PDF.");
                ui.add(egui::TextEdit::singleline(&mut self.report_print_path).hint_text("Full path to new family-history.html").desired_width(f32::INFINITY));
                ui.horizontal_wrapped(|ui|{
                    let id=PersonId::from_str(&self.report_person_id_str).ok();
                    if ui.add_enabled(id.is_some(),egui::Button::new("Export selected person")).clicked(){
                        self.export_print_report(id);
                    }
                    if ui.button("Export all people").clicked(){self.export_print_report(None);}
                });
                if !self.report_print_status.is_empty(){ui.label(&self.report_print_status);}
            });
            egui::ScrollArea::both()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.add(
                        egui::TextEdit::multiline(&mut self.report_output)
                            .font(egui::FontId::monospace(13.0))
                            .desired_rows(40)
                            .desired_width(f32::INFINITY),
                    );
                });
        });
    }

    fn export_print_report(&mut self, selected: Option<PersonId>) {
        if let Some(app) = &self.app {
            let path = std::path::Path::new(self.report_print_path.trim());
            self.report_print_status = match print_report::family(app, selected.as_ref(), path) {
                Ok(()) => "Printable report saved to the selected file.".into(),
                Err(e) => format!("Export refused: {e}"),
            };
        }
    }

    fn run_report(&mut self, f: impl Fn(&Application) -> kinforge_core::KinforgeResult<String>) {
        if let Some(app) = &self.app {
            self.report_output = f(app).unwrap_or_else(|e| e.to_string());
        }
    }

    fn run_person_report(
        &mut self,
        f: impl Fn(&Application, &PersonId) -> kinforge_core::KinforgeResult<String>,
    ) {
        let pid_str = self.report_person_id_str.trim().to_string();
        match PersonId::from_str(&pid_str) {
            Err(_) => {
                self.report_output =
                    "Error: enter a valid Person UUID in the Person ID field.".to_string();
            }
            Ok(pid) => {
                if let Some(app) = &self.app {
                    self.report_output = f(app, &pid).unwrap_or_else(|e| e.to_string());
                }
            }
        }
    }

    fn run_notes_search(&mut self) {
        let query = self.notes_search_query.clone();
        if let Some(app) = &self.app {
            self.notes_search_results = app.search_notes(&query).unwrap_or_default();
        }
    }
}

// ── Import / Export tab ───────────────────────────────────────────────────────

impl KinforgeApp {
    fn tab_import_export(&mut self, root: &mut egui::Ui) {
        egui::CentralPanel::default().show_inside(root, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
            ui.heading("Import / Export");
            ui.add_space(12.0);

            // Import
            ui.group(|ui| {
                ui.label(egui::RichText::new("Import GEDCOM (.ged)").strong());
                ui.add_space(4.0);
                egui::Grid::new("import_grid")
                    .num_columns(2)
                    .spacing([8.0, 6.0])
                    .show(ui, |ui| {
                        ui.label("File path:");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.import_path_str)
                                .desired_width(400.0),
                        );
                        ui.end_row();
                    });
                ui.add_space(4.0);
                if tracked_action(ui,"  Import GEDCOM  ").clicked() {
                    self.do_import_gedcom();
                }
            });

            ui.add_space(12.0);

            // Export
            ui.group(|ui| {
                ui.label(egui::RichText::new("Export GEDCOM (.ged)").strong());
                ui.label("For sharing genealogy, not backup. Media, original documents, research tasks, evidence claims and some place metadata are not included. Keep a native backup.");
                ui.add_space(4.0);
                egui::Grid::new("export_grid")
                    .num_columns(2)
                    .spacing([8.0, 6.0])
                    .show(ui, |ui| {
                        ui.label("File path:");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.export_path_str)
                                .desired_width(400.0),
                        );
                        ui.end_row();
                    });
                ui.add_space(4.0);
                if tracked_action(ui,"  Export GEDCOM  ").clicked() {
                    self.do_export_gedcom();
                }
            });

            ui.add_space(12.0);
            ui.group(|ui| {
                ui.strong("Complete native library (.db)");
                ui.label("Preserve the entire library, including managed originals, evidence, research tasks and sources. No aggregate JSON archive limit. External linked files are not embedded.");
                ui.label("Existing native library (for restore only):");
                ui.add(egui::TextEdit::singleline(&mut self.backup_source).desired_width(f32::INFINITY));
                ui.label("New destination file (must not exist):");
                ui.add(egui::TextEdit::singleline(&mut self.backup_destination).desired_width(f32::INFINITY));
                let enabled = self.backup_job.is_none() && !self.backup_destination.trim().is_empty();
                let source = self.app.as_ref().filter(|a| a.database().is_file_backed()).map(|a| a.config.database_path.clone());
                let mut work = None;
                ui.horizontal_wrapped(|ui| {
                    if tracked_control(ui.add_enabled(enabled && source.is_some(), egui::Button::new("Save complete library")), "native-archive:save").clicked() {
                        if let Some(source) = source {
                            work = Some(BackupWork::Copy { source, destination: PathBuf::from(self.backup_destination.trim()) });
                        }
                    }
                    if tracked_control(ui.add_enabled(enabled && !self.backup_source.trim().is_empty(), egui::Button::new("Restore to new library")), "native-archive:restore").clicked() {
                        work = Some(BackupWork::Restore { source: PathBuf::from(self.backup_source.trim()), destination: PathBuf::from(self.backup_destination.trim()) });
                    }
                });
                if let Some(work) = work {
                    if let Err(e) = self.start_backup_job(work) {
                        self.backup_status = e;
                    }
                    ui.ctx().request_repaint();
                }
                ui.label(&self.backup_status);
                ui.small("Open the restored copy as a separate local library. Never use a network share as a live SQLite database.");
            });

            if !self.ie_status.is_empty() {
                ui.add_space(12.0);
                let color = if self.ie_status.to_lowercase().contains("error") {
                    egui::Color32::RED
                } else {
                    egui::Color32::from_rgb(100, 220, 120)
                };
                ui.label(egui::RichText::new(&self.ie_status).color(color));
            }
            });
        });
    }

    fn do_import_gedcom(&mut self) {
        let path = self.import_path_str.trim().to_string();
        match std::fs::read_to_string(&path) {
            Err(e) => self.ie_status = format!("Read error: {}", e),
            Ok(content) => {
                if let Some(app) = &self.app {
                    match app.import_gedcom(&content) {
                        Ok(stats) => {
                            self.ie_status = format!(
                                "Imported: {} people, {} events, {} sources, {} relationships, {} skipped",
                                stats.people,
                                stats.events,
                                stats.sources,
                                stats.relationships,
                                stats.duplicates_skipped,
                            );
                            self.refresh_people();
                            self.refresh_sources();
                        }
                        Err(e) => self.ie_status = format!("Import error: {}", e),
                    }
                }
            }
        }
    }

    fn do_export_gedcom(&mut self) {
        let path = self.export_path_str.trim().to_string();
        if let Some(app) = &self.app {
            match export_gedcom_file_report(app.database(), std::path::Path::new(&path)) {
                Ok(coverage) => {
                    self.ie_status = format!("Exported GEDCOM to {}. {}", path, coverage)
                }
                Err(e) => self.ie_status = format!("Export error: {}", e),
            }
        }
    }
}

// ── Settings tab ──────────────────────────────────────────────────────────────

impl KinforgeApp {
    fn tab_settings(&mut self, root: &mut egui::Ui) {
        egui::CentralPanel::default().show_inside(root, |ui| {
            egui::ScrollArea::vertical().id_salt("settings_workspace").show(ui,|ui|{
            ui.heading("Settings");
            ui.add_space(8.);
            ui.heading("Appearance");
            ui.horizontal_wrapped(|ui| {
                ui.label("Theme");
                let mut appearance=self.appearance;
                for option in [Appearance::Dark,Appearance::Light] {
                    tracked_control(ui.selectable_value(&mut appearance,option,option.name()),option.name());
                }
                let reset=tracked_action(ui,"Reset theme").clicked();
                if reset {appearance=Appearance::default();}
                if reset || appearance!=self.appearance {
                    let saved=self.appearance_path.as_ref().map(|p| appearance.save(p)).transpose();
                    match saved {
                        Ok(_) => {
                            self.appearance=appearance;
                            apply_appearance(ui.ctx(),appearance);
                            self.appearance_status=if self.appearance_path.is_some() {"Appearance saved.".into()} else {"Appearance applied for this session.".into()};
                            ui.ctx().request_repaint();
                        }
                        Err(error)=>self.appearance_status=format!("Appearance not changed: {error}"),
                    }
                }
            });
            if !self.appearance_status.is_empty() {ui.label(&self.appearance_status);}
            ui.horizontal_wrapped(|ui| {
                ui.label("Interface size");
                let mut scale=self.interface_scale;
                for choice in [InterfaceScale::Compact,InterfaceScale::Standard,InterfaceScale::Large] {
                    tracked_control(ui.selectable_value(&mut scale,choice,format!("{} ({}%)",choice.name(),choice.percent())),choice.name());
                }
                let reset=tracked_action(ui,"Reset interface size").clicked();
                if reset {scale=InterfaceScale::default();}
                if reset || scale!=self.interface_scale {
                    let saved=self.appearance_path.as_ref().map(|p|scale.save(&p.with_file_name("desktop-scale"))).transpose();
                    match saved {
                        Ok(_)=>{
                            self.interface_scale=scale;
                            scale.apply(ui.ctx());
                            self.scale_status=if self.appearance_path.is_some() {"Interface size saved.".into()}else{"Interface size applied for this session.".into()};
                        },
                        Err(e)=>self.scale_status=format!("Interface size not changed: {e}"),
                    }
                }
            });
            if !self.scale_status.is_empty(){ui.label(&self.scale_status);}
            ui.small("Family-space and archival visualization canvases retain their specialized palettes.");
            ui.separator();
            ui.add_space(8.0);

            if let Some(app) = &self.app {
                egui::Grid::new("settings_grid")
                    .num_columns(2)
                    .spacing([12.0, 8.0])
                    .show(ui, |ui| {
                        ui.label(egui::RichText::new("Database path:").strong());
                        ui.add(egui::Label::new(app.config.database_path.display().to_string()).wrap());
                        ui.end_row();

                        ui.label(egui::RichText::new("Backup on open:").strong());
                        ui.label(app.config.backup_on_open.to_string());
                        ui.end_row();

                        ui.label(egui::RichText::new("Max backups:").strong());
                        ui.label(app.config.max_backups.to_string());
                        ui.end_row();
                        ui.label("Automatic backup interval:");
                        ui.label(if app.config.automatic_backup_minutes==0 {"Disabled".into()} else {format!("{} min",app.config.automatic_backup_minutes)});
                        ui.end_row();
                        ui.label("Backup changed data on close:");ui.label(app.config.backup_on_close.to_string());ui.end_row();
                        ui.label("Secondary backup directory:");ui.add(egui::Label::new(app.config.secondary_backup_dir.as_ref().map(|p|p.display().to_string()).unwrap_or_else(||"Not configured".into())).wrap());ui.end_row();
                    });

                if ui.add_enabled(self.backup_job.is_none()&&self.backup_settings.is_none(),egui::Button::new("Edit backup settings")).clicked(){
                    match backup_settings::Editor::load(self.startup_config.clone().or_else(Config::default_config_path),&app.config){
                        Ok(editor)=>self.backup_settings=Some(editor),
                        Err(e)=>self.backup_status=e,
                    }
                }
                ui.add_space(12.0);
                ui.heading("Database backup and recovery");
                match app.recovery_details() {
                    Ok(usage)=>{
                        ui.label(format!("Protected recovery history: {} points, {:.2} MiB stored / {:.2} MiB logical",usage.points.len(),usage.stored_bytes as f64/1048576.0,usage.logical_bytes as f64/1048576.0));
                        egui::CollapsingHeader::new("Recovery points").show(ui,|ui|{
                            egui::ScrollArea::vertical().max_height(180.0).show(ui,|ui|{
                                for point in usage.points{
                                    if ui.selectable_label(self.backup_source==point.path.display().to_string(),point.path.file_name().unwrap_or_default().to_string_lossy()).clicked(){
                                        self.backup_source=point.path.display().to_string();
                                    }
                                }
                            });
                        });
                    }
                    Err(e)=>{ui.colored_label(egui::Color32::RED,e.to_string());}
                }
                let ordinary=ui.add_enabled(self.backup_job.is_none(),egui::Button::new("Create verified backup now")).clicked();
                if let Ok(backup_dir) = app.backup_directory() {
                    if ui.button("Open backup folder").on_hover_text(backup_dir.display().to_string()).clicked() {
                        open_folder(&backup_dir);
                    }
                }
                ui.label("Backup file (for restore):");
                ui.add(egui::TextEdit::singleline(&mut self.backup_source).desired_width(f32::INFINITY));
                ui.label("New destination file (must not already exist):");
                ui.add(egui::TextEdit::singleline(&mut self.backup_destination).desired_width(f32::INFINITY));
                let mut work=None;
                ui.horizontal(|ui| {
                    let enabled=self.backup_job.is_none() && !self.backup_destination.trim().is_empty();
                    if ui.add_enabled(enabled,egui::Button::new("Back up to new file")).clicked() {
                        work=Some(BackupWork::Copy{source:app.config.database_path.clone(),destination:PathBuf::from(self.backup_destination.trim())});
                    }
                    if ui.add_enabled(enabled&&!self.backup_source.trim().is_empty(),egui::Button::new("Restore to new file")).clicked() {
                        work=Some(BackupWork::Restore{source:PathBuf::from(self.backup_source.trim()),destination:PathBuf::from(self.backup_destination.trim())});
                    }
                });
                if ordinary {if let Err(e)=self.queue_ordinary_backup(true){self.backup_status=e;}ui.ctx().request_repaint();}
                if let Some(work)=work {if let Err(e)=self.start_backup_job(work){self.backup_status=e;}ui.ctx().request_repaint();}
                ui.label(&self.backup_status);

            }

            ui.add_space(16.0);
            ui.separator();
            ui.label(
                egui::RichText::new(
                    "Backup settings take effect after saving; no restart required.\n\
                     The database path and unrelated configuration are not changed.",
                )
                .small()
                .color(desktop_style::tone(ui,[160,171,184],[73,91,108])),
            );

            ui.add_space(8.0);
            ui.separator();
            ui.label(
                egui::RichText::new(format!(
                    "Kinforge Family History v{}",
                    env!("CARGO_PKG_VERSION")
                ))
                .small()
                .color(egui::Color32::from_rgb(80, 140, 200)),
            );
            });
        });
    }
}

// ── Helpers ───────────────────────────────────────────────────────────────────

#[cfg(test)]
thread_local! {
    static ACTION_RECTS:std::cell::RefCell<std::collections::HashMap<String,egui::Rect>>=
        std::cell::RefCell::new(std::collections::HashMap::new());
}
fn tracked_control(response: egui::Response, _key: &str) -> egui::Response {
    #[cfg(test)]
    ACTION_RECTS.with(|rects| {
        rects.borrow_mut().insert(_key.to_owned(), response.rect);
    });
    response
}

fn person_count_label(count: usize) -> String {
    format!("{count} {}", if count == 1 { "person" } else { "people" })
}

fn tracked_action(ui: &mut egui::Ui, label: &str) -> egui::Response {
    tracked_control(ui.button(label), label)
}

fn relationship_endpoint_picker(
    ui: &mut egui::Ui,
    key: &str,
    people: &[Person],
    query: &mut String,
    selected: &mut PersonId,
    excluded: &PersonId,
) {
    let label = people
        .iter()
        .find(|p| p.id == *selected)
        .map(|p| format!("{} [{}]", p.display_name(), &p.id.as_str()[..8]))
        .unwrap_or_else(|| "Select person".into());
    let response = egui::ComboBox::from_id_salt(key)
        .selected_text(label)
        .show_ui(ui, |ui| {
            ui.add(egui::TextEdit::singleline(query).hint_text("Search recorded names"));
            let search = kinforge_core::models::RecordedNameSearch::new(query);
            let matches: Vec<_> = people
                .iter()
                .filter(|p| {
                    p.id != *excluded
                        && (search.is_empty() || p.names.iter().any(|n| search.matches(n)))
                })
                .collect();
            ui.small(format!("{} matching people", matches.len()));
            egui::ScrollArea::vertical().max_height(240.).show_rows(
                ui,
                24.,
                matches.len(),
                |ui, range| {
                    for p in &matches[range] {
                        let id = p.id.as_str();
                        tracked_control(
                            ui.selectable_value(
                                selected,
                                p.id.clone(),
                                format!("{} [{}]", p.display_name(), &id[..8]),
                            ),
                            &format!("{key}:{id}"),
                        )
                        .on_hover_text(id);
                    }
                },
            );
        });
    tracked_control(response.response, key);
}

fn relationship_label(rel: &Relationship, person: &PersonId) -> String {
    let first = &rel.person1_id == person;
    match rel.rel_type {
        RelationshipType::ParentChild => {
            if first {
                "Child"
            } else {
                "Parent"
            }
        }
        RelationshipType::AdoptiveParent => {
            if first {
                "Adopted child"
            } else {
                "Adoptive parent"
            }
        }
        RelationshipType::StepParent => {
            if first {
                "Stepchild"
            } else {
                "Stepparent"
            }
        }
        RelationshipType::Godparent => {
            if first {
                "Godchild"
            } else {
                "Godparent"
            }
        }
        RelationshipType::Foster => {
            if first {
                "Foster child"
            } else {
                "Foster parent"
            }
        }
        RelationshipType::Spouse => "Spouse",
        RelationshipType::Sibling => "Sibling",
        RelationshipType::HalfSibling => "Half sibling",
    }
    .into()
}

fn edit_optional(ui: &mut egui::Ui, label: &str, value: &mut Option<String>, multiline: bool) {
    ui.label(label);
    let mut text = value.clone().unwrap_or_default();
    let response = tracked_control(
        if multiline {
            ui.text_edit_multiline(&mut text)
        } else {
            ui.text_edit_singleline(&mut text)
        },
        label,
    );
    if response.changed() {
        *value = if text.is_empty() { None } else { Some(text) };
    }
}

fn opt_str(s: &str) -> Option<&str> {
    let t = s.trim();
    if t.is_empty() {
        None
    } else {
        Some(t)
    }
}

fn parse_event_type(s: &str) -> EventType {
    s.trim()
        .parse()
        .unwrap_or_else(|_| EventType::Other(s.trim().to_owned()))
}

fn parse_date(s: &str) -> Option<EventDate> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    EventDate::parse_calendar_input(s).or_else(|| Some(EventDate::Verbatim(s.to_owned())))
}

#[cfg(test)]
mod precision_tests {
    use super::*;

    #[test]
    fn editing_notes_keeps_typed_dates_and_event_type() {
        let mut event = Event::new(EventType::Military, PersonId::new());
        event.date = Some(EventDate::Approximate(
            kinforge_core::calendar::CivilDate::from_ymd_opt(1837, 12, 10).unwrap(),
        ));
        let mut edit = EventEdit::new(event.clone());
        edit.draft.notes = Some("Original transcription".into());
        let updated = edit.updated();
        assert_eq!(updated.date, event.date);
        assert_eq!(updated.event_type, event.event_type);
        assert_eq!(updated.person_id, event.person_id);
    }

    #[test]
    fn desktop_preserves_partial_and_original_dates() {
        assert_eq!(parse_date("1837"), Some(EventDate::Verbatim("1837".into())));
        assert_eq!(
            parse_date("1837-12"),
            Some(EventDate::Verbatim("DEC 1837".into()))
        );
        assert_eq!(
            parse_date("before Christmas 1837"),
            Some(EventDate::Verbatim("before Christmas 1837".into()))
        );
        assert_eq!(parse_date(""), None);
    }
}

fn sex_label(sex: &Sex) -> &'static str {
    match sex {
        Sex::Male => "♂ Male",
        Sex::Female => "♀ Female",
        Sex::Unknown => "Unknown",
    }
}

fn sex_color(sex: &Sex) -> egui::Color32 {
    match sex {
        Sex::Male => egui::Color32::from_rgb(100, 160, 220),
        Sex::Female => egui::Color32::from_rgb(220, 130, 160),
        Sex::Unknown => egui::Color32::GRAY,
    }
}

fn event_type_color(event_type: &EventType) -> egui::Color32 {
    match event_type {
        EventType::Birth => egui::Color32::from_rgb(100, 200, 120),
        EventType::Death => egui::Color32::from_rgb(180, 100, 100),
        EventType::Marriage => egui::Color32::from_rgb(200, 170, 80),
        EventType::Divorce | EventType::DivorceFiled => egui::Color32::from_rgb(200, 120, 80),
        EventType::Baptism
        | EventType::Christening
        | EventType::AdultChristening
        | EventType::Burial => egui::Color32::from_rgb(150, 150, 220),
        _ => egui::Color32::from_rgb(160, 160, 160),
    }
}

fn open_folder(path: &std::path::Path) {
    #[cfg(target_os = "windows")]
    let _ = std::process::Command::new("explorer").arg(path).spawn();
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open").arg(path).spawn();
    #[cfg(target_os = "linux")]
    let _ = std::process::Command::new("xdg-open").arg(path).spawn();
}

#[cfg(test)]
mod evidence_ui_tests {
    use super::*;
    #[test]
    fn source_year_validation_and_draft_preservation() {
        assert_eq!(parse_source_year(""), Ok(None));
        assert_eq!(parse_source_year("1837"), Ok(Some(1837)));
        assert!(parse_source_year("183x").is_err());
        assert!(parse_source_year("0").is_err());
        let mut source = Source::new("Register");
        source.year = Some(1837);
        source.notes = Some("Original wording".into());
        let editor = SourceEdit::new(Some(source.clone()));
        assert_eq!(editor.updated().unwrap(), source);
    }

    #[test]
    fn evidence_and_task_windows_render_with_real_database_state() {
        let mut ui = KinforgeApp::new();
        let app = Application::open_in_memory().unwrap();
        let person = app
            .add_person(Some("Synthetic"), Some("Research"), Sex::Unknown, None)
            .unwrap();
        let event = app
            .add_event(person.id.clone(), EventType::Birth, None, None, None)
            .unwrap();
        let source = app
            .add_source("Register", None, None, Some(1837), None, None)
            .unwrap();
        let citation = app
            .add_citation(
                source.id.clone(),
                event.id.clone(),
                Some("entry 29"),
                ConfidenceLevel::Primary,
                Some("Original wording"),
            )
            .unwrap();
        let task = app
            .add_task("Review", Some(person.id.clone()), TaskPriority::High, None)
            .unwrap();
        ui.app = Some(app);
        ui.refresh_people();
        ui.refresh_sources();
        ui.selected_source = Some(source.id.clone());
        ui.source_edit = Some(SourceEdit::new(Some(source.clone())));
        ui.citation_event = Some(event.id.clone());
        ui.citation_edit = Some(CitationEdit::new(event.id.clone(), Some(citation.clone())));
        ui.task_edit = Some((Some(task.clone()), task.clone()));
        ui.original_import = Some(OriginalImport {
            source_id: source.id.clone(),
            title: "Scan".into(),
            path: String::new(),
            kind: MediaType::Document,
        });
        let ctx = egui::Context::default();
        let _ = ctx.run_ui(egui::RawInput::default(), |ctx| {
            ui.tab_sources(ctx);
            ui.evidence_windows(ctx);
        });
        let _ = ctx.run_ui(egui::RawInput::default(), |ctx| {
            ui.tab_tasks(ctx);
            ui.evidence_windows(ctx);
        });
        let app = ui.app.as_ref().unwrap();
        assert_eq!(app.get_source(&source.id).unwrap(), source);
        assert_eq!(app.get_citation(&citation.id).unwrap(), citation);
        assert_eq!(app.get_task(&task.id).unwrap(), task);
        assert!(ui.source_edit.is_some() && ui.citation_edit.is_some() && ui.task_edit.is_some());
    }
}

#[cfg(test)]
mod startup_tests {
    use super::*;
    #[test]
    fn explicit_startup_view_requires_database_and_rejects_invalid_arguments() {
        let parse = |args: &[&str]| parse_startup_args(args.iter().map(|s| s.to_string()));
        assert!(parse(&["--tab", "tasks"]).is_err());
        assert!(parse(&["--db"]).is_err());
        assert!(parse(&["--db", "a.db", "--db", "b.db"]).is_err());
        assert!(parse(&["--db", "a.db", "--tab", "unknown"]).is_err());
        assert_eq!(
            parse(&["--db", "a.db", "--tab", "tasks"]).unwrap().tab,
            Tab::Tasks
        );
        let id = SourceId::new().to_string();
        assert_eq!(
            parse(&["--db", "a.db", "--source", &id]).unwrap().tab,
            Tab::Sources
        );
        assert!(parse(&["--db", "a.db", "--source", &id, "--tab", "tasks"]).is_err());
        let path = std::env::temp_dir().join(format!("kf-missing-{}.db", PersonId::new()));
        let mut app = KinforgeApp::new();
        app.apply_startup(
            parse_startup_args(["--db".to_string(), path.to_string_lossy().into_owned()]).unwrap(),
        );
        assert!(app.app.is_none());
        assert!(app.open_error.is_some());
        assert!(!path.exists());
    }
}

#[cfg(test)]
mod interactive_editor_tests {
    use super::*;
    fn frame(ctx: &egui::Context, app: &mut KinforgeApp, events: Vec<egui::Event>) {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1200.0, 900.0),
            )),
            events,
            ..Default::default()
        };
        let _ = ctx.run_ui(input, |ctx| {
            app.evidence_windows(ctx.ctx());
            app.relationship_windows(ctx.ctx());
            app.claim_window(ctx.ctx());
            app.place_window(ctx.ctx());
        });
    }
    fn click(ctx: &egui::Context, app: &mut KinforgeApp, label: &str) {
        for _ in 0..4 {
            frame(ctx, app, vec![]);
        }
        let pos =
            ACTION_RECTS.with(|rects| rects.borrow().get(label).expect("visible action").center());
        frame(ctx, app, vec![egui::Event::PointerMoved(pos)]);
        frame(
            ctx,
            app,
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        frame(
            ctx,
            app,
            vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
    }

    #[test]
    fn graphical_citation_picker_cancels_then_reuses_exact_evidence() {
        let mut ui = KinforgeApp::new();
        let app = Application::open_in_memory().unwrap();
        let p = app
            .add_person(Some("Same"), Some("Name"), Sex::Unknown, None)
            .unwrap();
        let q = app
            .add_person(Some("Same"), Some("Name"), Sex::Unknown, None)
            .unwrap();
        let from = app
            .add_event(p.id.clone(), EventType::Census, None, None, None)
            .unwrap();
        let to = app
            .add_event(q.id.clone(), EventType::Residence, None, None, None)
            .unwrap();
        let source = app.add_source_record(Source::new("Register")).unwrap();
        let original = app
            .add_citation(
                source.id.clone(),
                from.id.clone(),
                Some("Sheet 2"),
                ConfidenceLevel::Direct,
                Some("Exact wording"),
            )
            .unwrap();
        ui.app = Some(app);
        ui.refresh_people();
        ui.refresh_sources();
        let mut edit = CitationEdit::new(to.id.clone(), None);
        edit.page = Some("Unsubmitted draft".into());
        ui.citation_edit = Some(edit);
        let ctx = egui::Context::default();
        click(&ctx, &mut ui, "Find existing citation");
        assert!(ui.citation_edit.as_ref().unwrap().picker.is_some());
        click(&ctx, &mut ui, "Cancel citation search");
        let edit = ui.citation_edit.as_ref().unwrap();
        assert!(edit.picker.is_none());
        assert_eq!(edit.page.as_deref(), Some("Unsubmitted draft"));
        assert!(ui
            .app
            .as_ref()
            .unwrap()
            .list_citations_for_event(&to.id)
            .unwrap()
            .is_empty());
        click(&ctx, &mut ui, "Find existing citation");
        click(&ctx, &mut ui, &format!("reuse:{}", original.id));
        let edit = ui.citation_edit.as_ref().unwrap();
        assert!(edit.picker.is_none());
        assert_eq!(edit.reuse.as_ref().unwrap().0, original);
        assert_eq!(edit.page, original.page);
        assert!(ui
            .app
            .as_ref()
            .unwrap()
            .list_citations_for_event(&to.id)
            .unwrap()
            .is_empty());
        click(&ctx, &mut ui, "Save citation");
        assert!(ui.citation_edit.is_none(), "{}", ui.status_msg);
        let app = ui.app.as_ref().unwrap();
        let saved = app.list_citations_for_event(&to.id).unwrap();
        assert_eq!(saved.len(), 1);
        assert_ne!(saved[0].id, original.id);
        assert_eq!(saved[0].source_id, original.source_id);
        assert_eq!(app.get_citation(&original.id).unwrap(), original);
    }

    #[test]
    fn desktop_citation_reuse_reviews_and_saves_independent_record() {
        let mut ui = KinforgeApp::new();
        let app = Application::open_in_memory().unwrap();
        let p = app
            .add_person(Some("Synthetic"), None, Sex::Unknown, None)
            .unwrap();
        let from = app
            .add_event(p.id.clone(), EventType::Birth, None, None, None)
            .unwrap();
        let to = app
            .add_event(p.id.clone(), EventType::Baptism, None, None, None)
            .unwrap();
        let source = app
            .add_source_record(Source::new("Parish register"))
            .unwrap();
        let template = app
            .add_citation(
                source.id.clone(),
                from.id.clone(),
                Some("page 3"),
                ConfidenceLevel::Direct,
                Some("Original transcription"),
            )
            .unwrap();
        ui.app = Some(app);
        ui.refresh_sources();
        let mut editor = CitationEdit::new(to.id.clone(), None);
        editor.reuse_id = template.id.to_string();
        ui.citation_edit = Some(editor);
        let ctx = egui::Context::default();
        click(&ctx, &mut ui, "Review citation reuse");
        let edit = ui.citation_edit.as_ref().unwrap();
        assert!(edit.reuse.is_some(), "{}", edit.reuse_error);
        assert_eq!(edit.page, template.page);
        assert_eq!(edit.confidence, ConfidenceLevel::Secondary);
        assert_eq!(edit.notes, template.notes);
        assert!(ui
            .app
            .as_ref()
            .unwrap()
            .list_citations_for_event(&to.id)
            .unwrap()
            .is_empty());
        click(&ctx, &mut ui, "Save citation");
        assert!(ui.citation_edit.is_none(), "{}", ui.status_msg);
        let app = ui.app.as_ref().unwrap();
        let copied = app.list_citations_for_event(&to.id).unwrap();
        assert_eq!(copied.len(), 1);
        assert_ne!(copied[0].id, template.id);
        assert_eq!(copied[0].source_id, template.source_id);
        assert_eq!(copied[0].notes, template.notes);
        assert_eq!(app.get_citation(&template.id).unwrap(), template);
    }

    #[test]
    fn source_guidance_preserves_draft_and_bibliographic_copy_excludes_evidence() {
        use kinforge_core::models::source_template::SourceTemplate;
        let mut ui = KinforgeApp::new();
        let app = Application::open_in_memory().unwrap();
        let mut original = Source::new("Original family register");
        original.notes = Some("Diplomatic transcription".into());
        original.author = Some("Recorded creator".into());
        original.year = Some(1837);
        let original = app.add_source_record(original).unwrap();
        ui.app = Some(app);
        ui.refresh_sources();
        let mut edit = SourceEdit::from_bibliography(&original);
        edit.draft.title = "Reviewed separate register".into();
        edit.draft.publication = Some("Recorded imprint".into());
        let id = edit.draft.id.clone();
        ui.source_edit = Some(edit);
        let ctx = egui::Context::default();
        click(&ctx, &mut ui, "source-template:open");
        // The popup must contain real interactive template rows.
        click(&ctx, &mut ui, "source-template:bible");
        let editor = ui.source_edit.as_ref().unwrap();
        assert_eq!(editor.template, Some(SourceTemplate::FamilyBible));
        assert_eq!(editor.draft.id, id);
        assert_eq!(editor.draft.title, "Reviewed separate register");
        assert_eq!(
            editor.draft.publication.as_deref(),
            Some("Recorded imprint")
        );
        assert!(editor.draft.notes.is_none());
        assert_eq!(ui.app.as_ref().unwrap().list_sources().unwrap().len(), 1);
        click(&ctx, &mut ui, "Save source");
        assert!(ui.source_edit.is_none(), "{}", ui.status_msg);
        let app = ui.app.as_ref().unwrap();
        assert_eq!(app.get_source(&original.id).unwrap(), original);
        let saved = app.get_source(&id).unwrap();
        assert_eq!(saved.title, "Reviewed separate register");
        assert_eq!(saved.year, Some(1837));
        assert!(saved.notes.is_none());
        assert!(app.list_citations_for_source(&id).unwrap().is_empty());
    }

    #[test]
    fn desktop_save_actions_commit_sources_citations_tasks_claims_and_relationships() {
        let mut ui = KinforgeApp::new();
        let app = Application::open_in_memory().unwrap();
        let p = app
            .add_person(Some("Research"), Some("Subject"), Sex::Unknown, None)
            .unwrap();
        let q = app
            .add_person(Some("Second"), None, Sex::Unknown, None)
            .unwrap();
        let ev = app
            .add_event(
                p.id.clone(),
                EventType::Birth,
                Some(EventDate::Verbatim("1837".into())),
                None,
                None,
            )
            .unwrap();
        let rel = app
            .add_relationship(
                RelationshipType::ParentChild,
                q.id.clone(),
                p.id.clone(),
                None,
            )
            .unwrap();
        ui.app = Some(app);
        ui.refresh_people();
        let ctx = egui::Context::default();
        let mut source = SourceEdit::new(None);
        source.draft.title = "Original register".into();
        source.year_text = "183x".into();
        ui.source_edit = Some(source);
        click(&ctx, &mut ui, "Save source");
        assert!(ui.app.as_ref().unwrap().list_sources().unwrap().is_empty());
        assert!(ui.source_edit.is_some());
        ui.source_edit.as_mut().unwrap().year_text = "1837".into();
        click(&ctx, &mut ui, "Save source");
        assert!(ui.source_edit.is_none(), "{}", ui.status_msg);
        let source = ui.app.as_ref().unwrap().list_sources().unwrap().remove(0);
        let mut citation = CitationEdit::new(ev.id.clone(), None);
        citation.source_id = Some(source.id.clone());
        citation.page = Some("folio 150".into());
        citation.notes = Some("Original transcription".into());
        ui.citation_edit = Some(citation);
        click(&ctx, &mut ui, "Save citation");
        assert_eq!(
            ui.app
                .as_ref()
                .unwrap()
                .list_citations_for_event(&ev.id)
                .unwrap()
                .len(),
            1
        );
        assert!(ui.citation_edit.is_none());
        let mut task = Task::new("Review the record");
        task.person_id = Some(p.id.clone());
        ui.task_edit = Some((None, task.clone()));
        click(&ctx, &mut ui, "Save task");
        assert_eq!(ui.app.as_ref().unwrap().get_task(&task.id).unwrap(), task);
        let mut claim = EvidenceClaim::new(p.id.clone(), source.id.clone());
        claim.field = "Mother".into();
        claim.proposed_value = "Uncertain reading".into();
        ui.claim_edit = Some((None, claim.clone()));
        click(&ctx, &mut ui, "Save claim");
        assert_eq!(ui.app.as_ref().unwrap().list_claims().unwrap(), vec![claim]);
        let mut revised = rel.clone();
        revised.notes = Some("Supported link".into());
        ui.edit_relationship = Some((rel, revised.clone()));
        click(&ctx, &mut ui, "Save relationship");
        assert_eq!(
            ui.app
                .as_ref()
                .unwrap()
                .get_relationship(&revised.id)
                .unwrap(),
            revised
        );
        let mut place = PlaceEdit::new(None);
        place.draft.name = "Historic Town".into();
        place.lat = "invalid".into();
        ui.place_edit = Some(place);
        click(&ctx, &mut ui, "Save place");
        assert!(ui.place_edit.is_some());
        assert!(ui.app.as_ref().unwrap().list_places().unwrap().is_empty());
        ui.place_edit.as_mut().unwrap().lat = "48.5".into();
        click(&ctx, &mut ui, "Save place");
        assert!(ui.place_edit.is_none(), "{}", ui.status_msg);
        let place = ui.app.as_ref().unwrap().list_places().unwrap().remove(0);
        let event = ui
            .app
            .as_ref()
            .unwrap()
            .add_event_at_place(
                p.id.clone(),
                EventType::Baptism,
                None,
                Some(place.id.clone()),
                None,
            )
            .unwrap();
        assert_eq!(event.place_id, Some(place.id));
        assert_eq!(ui.app.as_ref().unwrap().list_places().unwrap().len(), 1);
    }
}

#[cfg(test)]
mod background_backup_tests {
    use super::*;
    struct Fixture(PathBuf);
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    fn fixture() -> (Fixture, KinforgeApp) {
        let path = std::env::temp_dir().join(format!("kf-ui-worker-{}", PersonId::new()));
        std::fs::create_dir(&path).unwrap();
        let cfg = Config {
            database_path: path.join("family.db"),
            backup_on_open: false,
            backup_on_close: true,
            automatic_backup_minutes: 0,
            secondary_backup_dir: Some(path.join("secondary")),
            ..Default::default()
        };
        let mut ui = KinforgeApp::new();
        ui.app = Some(Application::open_desktop(cfg).unwrap());
        (Fixture(path), ui)
    }
    fn complete(ui: &mut KinforgeApp) -> Result<(), String> {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            if let Some(result) = ui.finish_backup_job() {
                return result;
            }
            assert!(std::time::Instant::now() < deadline, "Worker timed out");
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    fn drive_switch(ui: &mut KinforgeApp) {
        let ctx = egui::Context::default();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while ui.library_switch.is_some() {
            let _ = ctx.run_ui(egui::RawInput::default(), |root| {
                ui.library_switch_barrier(root);
            });
            assert!(std::time::Instant::now() < deadline, "Switch timed out");
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    #[test]
    fn library_switch_preserves_exact_data_and_clears_cross_library_state() {
        let (fixture, mut ui) = fixture();
        let old = ui.app.as_ref().unwrap();
        let a = old
            .add_person(Some("Same"), Some("Name"), Sex::Unknown, None)
            .unwrap();
        old.set_person_bookmark(&a.id, true).unwrap();
        let old_path = old.config.database_path.clone();
        let mut cfg = old.config.clone();
        cfg.database_path = fixture.0.join("other.db");
        let target = Application::open_desktop(cfg).unwrap();
        let b = target
            .add_person(Some("Same"), Some("Name"), Sex::Unknown, None)
            .unwrap();
        let target_path = target.config.database_path.clone();
        drop(target);
        ui.refresh_people();
        ui.selected_person_id = Some(a.id.clone());
        ui.refresh_selected_person();
        ui.report_output = "Old private report".into();
        ui.people_search = "Old search".into();
        ui.edit_person = Some((a.clone(), a.clone()));
        assert!(ui.request_library_switch(&target_path).is_err());
        ui.edit_person = None;
        assert!(ui.request_library_switch(&old_path).is_err());
        let missing = fixture.0.join("missing.db");
        assert!(ui.request_library_switch(&missing).is_err());
        assert!(!missing.exists());
        ui.request_library_switch(&target_path).unwrap();
        drive_switch(&mut ui);
        assert_eq!(ui.app.as_ref().unwrap().config.database_path, target_path);
        assert_eq!(ui.people, vec![b]);
        assert!(ui.selected_person_id.is_none());
        assert!(ui.report_output.is_empty());
        assert!(ui.people_search.is_empty());
        assert!(ui.person_back.is_empty());
        assert!(!ui.person_groups.bookmarked(&a.id));
        assert_eq!(ui.recent_libraries, vec![old_path.clone()]);
        assert!(ui.app.as_ref().unwrap().config.backup_on_close);
        ui.request_library_switch(&old_path).unwrap();
        drive_switch(&mut ui);
        assert_eq!(ui.people, vec![a.clone()]);
        assert!(ui.person_groups.bookmarked(&a.id));
        assert_eq!(ui.recent_libraries, vec![target_path]);
    }

    #[test]
    fn new_library_creation_is_isolated_and_no_overwrite() {
        let (fixture, mut ui) = fixture();
        let old = ui.app.as_ref().unwrap();
        let a = old
            .add_person(Some("Original"), None, Sex::Unknown, None)
            .unwrap();
        let previous = old.config.database_path.clone();
        let mut cfg = old.config.clone();
        let new_path = fixture.0.join("New library.db");
        let existing = fixture.0.join("existing.db");
        std::fs::write(&existing, b"unrelated original").unwrap();
        assert!(ui.request_library_change(&existing, true).is_err());
        assert_eq!(std::fs::read(&existing).unwrap(), b"unrelated original");
        assert!(ui.request_library_change(&previous, true).is_err());
        let sidecar_path = fixture.0.join("sidecar.db");
        let sidecar = fixture.0.join("sidecar.db-wal");
        std::fs::write(&sidecar, b"existing sidecar").unwrap();
        cfg.database_path = sidecar_path.clone();
        assert!(Application::create_new_desktop(cfg).is_err());
        assert!(!sidecar_path.exists());
        assert_eq!(std::fs::read(&sidecar).unwrap(), b"existing sidecar");
        ui.refresh_people();
        ui.request_library_change(&new_path, true).unwrap();
        drive_switch(&mut ui);
        assert!(ui.library_error.is_none());
        assert_eq!(
            ui.app.as_ref().unwrap().config.database_path,
            new_path.canonicalize().unwrap()
        );
        assert!(ui.people.is_empty());
        assert!(ui
            .app
            .as_ref()
            .unwrap()
            .list_person_groups()
            .unwrap()
            .is_empty());
        assert!(ui.app.as_ref().unwrap().config.backup_on_close);
        ui.request_library_switch(&previous).unwrap();
        drive_switch(&mut ui);
        assert_eq!(ui.people, vec![a]);
        assert!(new_path.exists());
    }

    #[test]
    fn new_library_creation_refuses_failed_backup() {
        let (fixture, mut ui) = fixture();
        let old = ui.app.as_ref().unwrap();
        let a = old
            .add_person(Some("Original"), None, Sex::Unknown, None)
            .unwrap();
        let previous = old.config.database_path.clone();
        let new_path = fixture.0.join("New library.db");
        std::fs::write(fixture.0.join("secondary"), b"blocked").unwrap();
        ui.refresh_people();
        ui.request_library_change(&new_path, true).unwrap();
        drive_switch(&mut ui);
        assert!(ui.library_error.is_some());
        assert!(!new_path.exists());
        assert_eq!(ui.people, vec![a]);
        assert_eq!(ui.app.as_ref().unwrap().config.database_path, previous);
    }

    #[test]
    fn library_switch_refuses_failed_backup_and_invalid_target() {
        let (fixture, mut ui) = fixture();
        let old = ui.app.as_ref().unwrap();
        let a = old
            .add_person(Some("Original"), None, Sex::Unknown, None)
            .unwrap();
        let old_path = old.config.database_path.clone();
        let mut cfg = old.config.clone();
        cfg.database_path = fixture.0.join("other.db");
        let target = Application::open_desktop(cfg).unwrap();
        let path = target.config.database_path.clone();
        drop(target);
        std::fs::write(fixture.0.join("secondary"), b"not a directory").unwrap();
        ui.refresh_people();
        ui.request_library_switch(&path).unwrap();
        drive_switch(&mut ui);
        assert!(ui.library_error.is_some());
        assert_eq!(ui.app.as_ref().unwrap().config.database_path, old_path);
        assert_eq!(ui.people, vec![a.clone()]);
        // Test an invalid target separately with an explicitly disabled backup
        // policy on this isolated fixture, not the production configuration.
        ui.app.as_mut().unwrap().config.backup_on_close = false;
        ui.backup_on_open_pending = false;
        let invalid = fixture.0.join("invalid.db");
        std::fs::write(&invalid, b"not sqlite").unwrap();
        ui.request_library_switch(&invalid).unwrap();
        drive_switch(&mut ui);
        assert!(ui.library_error.is_some());
        assert_eq!(ui.app.as_ref().unwrap().config.database_path, old_path);
        assert_eq!(ui.people, vec![a]);
        assert_eq!(std::fs::read(invalid).unwrap(), b"not sqlite");
    }

    #[test]
    fn background_job_is_single_flight_and_keeps_editor_available() {
        let (_fixture, mut ui) = fixture();
        let app = ui.app.as_ref().unwrap();
        let request = app.prepare_backup(true).unwrap().unwrap();
        let (release, wait) = std::sync::mpsc::channel();
        ui.backup_job = Some(std::thread::spawn(move || {
            wait.recv().unwrap();
            BackupWork::Ordinary(request).execute()
        }));
        assert!(ui.finish_backup_job().is_none());
        assert!(ui.queue_ordinary_backup(true).is_err());
        ui.app
            .as_ref()
            .unwrap()
            .add_person(Some("While backup pending"), None, Sex::Unknown, None)
            .unwrap();
        let ctx = egui::Context::default();
        let _ = ctx.run_ui(egui::RawInput::default(), |ctx| {
            assert!(!ui.automatic_backup(ctx));
        });
        release.send(()).unwrap();
        complete(&mut ui).unwrap();
        assert!(ui
            .app
            .as_ref()
            .unwrap()
            .prepare_backup(false)
            .unwrap()
            .is_some());
        assert!(ui.queue_ordinary_backup(false).unwrap());
        complete(&mut ui).unwrap();
        assert!(!ui.queue_ordinary_backup(false).unwrap());
    }

    #[test]
    fn close_barrier_waits_for_worker_and_rechecks_dirty_state() {
        let (_fixture, mut ui) = fixture();
        ui.queue_ordinary_backup(true).unwrap();
        ui.app
            .as_ref()
            .unwrap()
            .add_person(Some("Late edit"), None, Sex::Unknown, None)
            .unwrap();
        ui.closing_for_backup = true;
        let ctx = egui::Context::default();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !ui.close_without_backup {
            let _ = ctx.run_ui(egui::RawInput::default(), |ctx| {
                assert!(ui.automatic_backup(ctx));
            });
            assert!(
                std::time::Instant::now() < deadline,
                "Close did not complete"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(ui.backup_job.is_none());
        assert!(ui
            .app
            .as_ref()
            .unwrap()
            .prepare_backup(false)
            .unwrap()
            .is_none());
        assert!(ui.backup_error.is_none());
    }

    #[test]
    fn close_failure_requires_explicit_decision_and_worker_panic_is_reported() {
        let (fixture, mut ui) = fixture();
        std::fs::write(fixture.0.join("secondary"), b"invalid directory").unwrap();
        ui.queue_ordinary_backup(true).unwrap();
        ui.closing_for_backup = true;
        let ctx = egui::Context::default();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !ui.backup_close_prompt {
            let _ = ctx.run_ui(egui::RawInput::default(), |ctx| {
                assert!(ui.automatic_backup(ctx));
            });
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(!ui.close_without_backup);
        assert!(ui.backup_error.is_some());
        assert!(ui
            .app
            .as_ref()
            .unwrap()
            .prepare_backup(false)
            .unwrap()
            .is_some());
        ui.closing_for_backup = false;
        ui.backup_close_prompt = false;
        ui.backup_job = Some(std::thread::spawn(|| panic!("synthetic worker failure")));
        assert!(complete(&mut ui).is_err());
        assert!(ui
            .backup_error
            .as_ref()
            .unwrap()
            .contains("terminated unexpectedly"));
        std::fs::remove_file(fixture.0.join("secondary")).unwrap();
        ui.queue_ordinary_backup(true).unwrap();
        complete(&mut ui).unwrap();
        assert!(ui.backup_error.is_none());
    }

    fn close_request(ctx: &egui::Context, ui: &mut KinforgeApp) {
        let mut input = egui::RawInput::default();
        input
            .viewports
            .get_mut(&egui::ViewportId::ROOT)
            .unwrap()
            .events
            .push(egui::ViewportEvent::Close);
        let output = ctx.run_ui(input, |ctx| {
            assert!(ui.automatic_backup(ctx));
        });
        let commands = &output
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .unwrap()
            .commands;
        assert!(commands.contains(&egui::ViewportCommand::CancelClose));
    }

    #[test]
    fn actual_close_event_cancels_until_verified_copy_and_retry() {
        let (fixture, mut ui) = fixture();
        std::fs::write(fixture.0.join("secondary"), b"invalid").unwrap();
        let ctx = egui::Context::default();
        close_request(&ctx, &mut ui);
        assert!(ui.closing_for_backup);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !ui.backup_close_prompt {
            let _ = ctx.run_ui(egui::RawInput::default(), |ctx| {
                assert!(ui.automatic_backup(ctx));
            });
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(!ui.close_without_backup);
        std::fs::remove_file(fixture.0.join("secondary")).unwrap();
        for _ in 0..4 {
            let _ = ctx.run_ui(egui::RawInput::default(), |ctx| {
                ui.automatic_backup(ctx);
            });
        }
        let pos = ACTION_RECTS.with(|r| r.borrow().get("Retry backup").unwrap().center());
        for pressed in [true, false] {
            let input = egui::RawInput {
                events: vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                ..Default::default()
            };
            let _ = ctx.run_ui(input, |ctx| {
                ui.automatic_backup(ctx);
            });
        }
        assert!(!ui.backup_close_prompt, "Retry control did not activate");
        while !ui.close_without_backup {
            let _ = ctx.run_ui(egui::RawInput::default(), |ctx| {
                assert!(ui.automatic_backup(ctx));
            });
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(ui.backup_job.is_none());
        assert!(ui.backup_error.is_none());
    }

    #[test]
    fn manual_copy_restore_and_startup_with_periodic_disabled() {
        let (fixture, mut ui) = fixture();
        let app = ui.app.as_ref().unwrap();
        app.add_person(Some("Synthetic"), None, Sex::Unknown, None)
            .unwrap();
        let source = app.config.database_path.clone();
        let copy = fixture.0.join("copy.db");
        let restored = fixture.0.join("restored.db");
        ui.start_backup_job(BackupWork::Copy {
            source,
            destination: copy.clone(),
        })
        .unwrap();
        complete(&mut ui).unwrap();
        ui.start_backup_job(BackupWork::Restore {
            source: copy.clone(),
            destination: restored.clone(),
        })
        .unwrap();
        complete(&mut ui).unwrap();
        let cfg = Config {
            database_path: restored.clone(),
            backup_on_open: false,
            ..Default::default()
        };
        assert_eq!(
            Application::open_desktop(cfg)
                .unwrap()
                .list_people()
                .unwrap()
                .len(),
            1
        );
        let original = std::fs::read(&copy).unwrap();
        ui.start_backup_job(BackupWork::Restore {
            source: restored,
            destination: copy.clone(),
        })
        .unwrap();
        assert!(complete(&mut ui).is_err());
        assert_eq!(std::fs::read(&copy).unwrap(), original);
        ui.backup_on_open_pending = true;
        let ctx = egui::Context::default();
        let _ = ctx.run_ui(egui::RawInput::default(), |ctx| {
            assert!(!ui.automatic_backup(ctx));
        });
        assert!(ui.backup_job.is_some());
        complete(&mut ui).unwrap();
        assert!(ui.backup_error.is_none());
        assert!(ui
            .app
            .as_ref()
            .unwrap()
            .prepare_backup(false)
            .unwrap()
            .is_none());
    }
}

#[cfg(test)]
mod gedcom_pointer_tests {
    use super::*;

    fn frame(ctx: &egui::Context, app: &mut KinforgeApp, events: Vec<egui::Event>) {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1200.0, 900.0),
            )),
            events,
            ..Default::default()
        };
        let _ = ctx.run_ui(input, |ctx| app.tab_import_export(ctx));
    }
    fn click(ctx: &egui::Context, app: &mut KinforgeApp, label: &str) {
        for _ in 0..4 {
            frame(ctx, app, vec![]);
        }
        let pos = ACTION_RECTS.with(|rects| {
            rects
                .borrow()
                .get(label)
                .expect("visible GEDCOM action")
                .center()
        });
        frame(ctx, app, vec![egui::Event::PointerMoved(pos)]);
        frame(
            ctx,
            app,
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        frame(
            ctx,
            app,
            vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
    }

    #[test]
    fn desktop_gedcom_controls_import_export_and_handle_failure() {
        let dir = std::env::temp_dir().join(format!("kf-desktop-exchange-{}", PersonId::new()));
        std::fs::create_dir(&dir).unwrap();
        struct Cleanup(std::path::PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let _cleanup = Cleanup(dir.clone());
        let source = dir.join("fixture.ged");
        let invalid = dir.join("truncated.ged");
        let output = dir.join("export.ged");
        std::fs::write(
            &source,
            concat!(
                "0 HEAD\n0 @I1@ INDI\n1 NAME Test /Person/\n",
                "1 BIRT\n2 DATE @#DJULIAN@ 10 DEC 1837\n1 OCCU Weaver\n",
                "1 EVEN\n2 TYPE Birth\n0 TRLR\n"
            ),
        )
        .unwrap();
        std::fs::write(&invalid, "0 HEAD\n0 @I2@ INDI\n1 NAME Invalid /Record/\n").unwrap();
        let mut ui = KinforgeApp::new();
        ui.app = Some(Application::open_in_memory().unwrap());
        let ctx = egui::Context::default();
        ui.import_path_str = source.to_string_lossy().into_owned();
        click(&ctx, &mut ui, "  Import GEDCOM  ");
        assert!(ui.ie_status.starts_with("Imported:"), "{}", ui.ie_status);
        assert_eq!(ui.app.as_ref().unwrap().list_people().unwrap().len(), 1);
        let events = ui
            .app
            .as_ref()
            .unwrap()
            .database()
            .list_all_events()
            .unwrap();
        assert_eq!(events.len(), 3);
        assert!(events
            .iter()
            .any(|e| e.event_type == EventType::Other("Birth".into())));
        assert!(events
            .iter()
            .any(|e| e.date == Some(EventDate::Verbatim("@#DJULIAN@ 10 DEC 1837".into()))));
        ui.import_path_str = invalid.to_string_lossy().into_owned();
        click(&ctx, &mut ui, "  Import GEDCOM  ");
        assert!(
            ui.ie_status.starts_with("Import error:"),
            "{}",
            ui.ie_status
        );
        assert_eq!(ui.app.as_ref().unwrap().list_people().unwrap().len(), 1);
        ui.export_path_str = output.to_string_lossy().into_owned();
        click(&ctx, &mut ui, "  Export GEDCOM  ");
        assert!(
            ui.ie_status.starts_with("Exported GEDCOM"),
            "{}",
            ui.ie_status
        );
        assert!(ui.ie_status.contains("not a native backup"));
        let original = std::fs::read(&output).unwrap();
        let restored = Application::open_in_memory().unwrap();
        restored
            .import_gedcom(std::str::from_utf8(&original).unwrap())
            .unwrap();
        assert_eq!(restored.database().list_all_events().unwrap().len(), 3);
        click(&ctx, &mut ui, "  Export GEDCOM  ");
        assert!(
            ui.ie_status.starts_with("Export error:"),
            "{}",
            ui.ie_status
        );
        assert_eq!(std::fs::read(&output).unwrap(), original);
    }
}

#[cfg(test)]
mod full_window_acceptance {
    use super::*;

    fn frame(
        ctx: &egui::Context,
        app: &mut KinforgeApp,
        size: egui::Vec2,
        events: Vec<egui::Event>,
    ) {
        ACTION_RECTS.with(|r| r.borrow_mut().clear());
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
            events,
            ..Default::default()
        };
        let output = ctx.run_ui(input, |root| app.render(root));
        assert!(!output.shapes.is_empty(), "full window did not render");
    }
    fn click(ctx: &egui::Context, app: &mut KinforgeApp, size: egui::Vec2, label: &str) {
        for _ in 0..3 {
            frame(ctx, app, size, vec![]);
        }
        let pos = ACTION_RECTS.with(|r| {
            r.borrow()
                .get(label)
                .unwrap_or_else(|| panic!("missing full-window control: {label}"))
                .center()
        });
        assert!(
            egui::Rect::from_min_size(egui::Pos2::ZERO, size).contains(pos),
            "control outside viewport: {label}"
        );
        frame(ctx, app, size, vec![egui::Event::PointerMoved(pos)]);
        frame(
            ctx,
            app,
            size,
            vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        frame(
            ctx,
            app,
            size,
            vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
    }

    #[test]
    fn status_person_count_handles_singular_and_plural() {
        assert_eq!(person_count_label(0), "0 people");
        assert_eq!(person_count_label(1), "1 person");
        assert_eq!(person_count_label(2), "2 people");
        assert_eq!(person_count_label(100_000), "100000 people");
    }

    #[test]
    fn explicit_clear_resets_damaged_recent_history_without_enabling_it() {
        let dir = std::env::temp_dir().join(format!("kf-history-clear-{}", PersonId::new()));
        std::fs::create_dir(&dir).unwrap();
        struct Cleanup(PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let _cleanup = Cleanup(dir.clone());
        let preference = dir.join("recent.json");
        let damaged = b"invalid history containing private-path.db";
        std::fs::write(&preference, damaged).unwrap();
        let mut ui = KinforgeApp::new();
        ui.recent_history_path = Some(preference.clone());
        ui.load_recent_history();
        assert!(ui.recent_history_error.is_some());
        assert!(!ui.remember_recent_libraries);
        assert_eq!(std::fs::read(&preference).unwrap(), damaged);
        ui.forget_recent_history();
        assert!(ui.recent_history_error.is_none());
        assert!(ui.recent_libraries.is_empty());
        assert!(!ui.remember_recent_libraries);
        assert_eq!(recent_libraries::load(&preference).unwrap(), None);
        assert!(!std::fs::read_to_string(&preference)
            .unwrap()
            .contains("private-path.db"));

        // An ordinary session-only clear must not create a preference file.
        std::fs::remove_file(&preference).unwrap();
        ui.recent_libraries.push(dir.join("session.db"));
        ui.forget_recent_history();
        assert!(ui.recent_libraries.is_empty());
        assert!(!preference.exists());

        // A failed reset remains visible; do not report a successful clear.
        std::fs::create_dir(&preference).unwrap();
        ui.load_recent_history();
        assert!(ui.recent_history_error.is_some());
        ui.recent_libraries.push(dir.join("session.db"));
        ui.forget_recent_history();
        assert!(ui.recent_history_error.is_some());
        assert_eq!(ui.recent_libraries, vec![dir.join("session.db")]);
        assert!(preference.is_dir());
    }

    #[test]
    fn startup_explicit_create_and_open_do_not_overwrite_or_implicitly_create() {
        let dir = std::env::temp_dir().join(format!("kf-create-startup-{}", PersonId::new()));
        std::fs::create_dir(&dir).unwrap();
        struct Cleanup(PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let _cleanup = Cleanup(dir.clone());
        let config = dir.join("test.toml");
        let settings = "database_path = 'unused.db'\nbackup_on_open = false\nbackup_on_close = false\nautomatic_backup_minutes = 0\nmax_backups = 10\nlog_level = 'warn'\n";
        std::fs::write(&config, settings).unwrap();
        let mut ui = KinforgeApp::new();
        ui.startup_config = Some(config.clone());
        let missing = dir.join("new.db");
        ui.db_path_str = missing.display().to_string();
        let ctx = egui::Context::default();
        apply_desktop_style(&ctx);
        let size = egui::vec2(900., 600.);
        click(&ctx, &mut ui, size, "startup:open");
        assert!(ui.app.is_none());
        assert!(!missing.exists());
        let occupied = dir.join("occupied.db");
        std::fs::write(&occupied, b"existing file").unwrap();
        ui.db_path_str = occupied.display().to_string();
        click(&ctx, &mut ui, size, "startup:create");
        assert!(ui.app.is_none());
        assert_eq!(std::fs::read(&occupied).unwrap(), b"existing file");
        ui.db_path_str = missing.display().to_string();
        click(&ctx, &mut ui, size, "startup:create");
        assert!(ui.app.is_some());
        assert!(ui.open_error.is_none());
        assert!(ui.people.is_empty());
        assert!(missing.exists());
        assert_eq!(
            ui.app.as_ref().unwrap().config.database_path,
            missing.canonicalize().unwrap()
        );
        assert_eq!(std::fs::read_to_string(&config).unwrap(), settings);
        let another = dir.join("another.db");
        ui.db_path_str = another.display().to_string();
        ui.startup_library_action(false, true);
        assert!(!another.exists());
        assert_eq!(
            ui.app.as_ref().unwrap().config.database_path,
            missing.canonicalize().unwrap()
        );
    }

    #[test]
    fn recent_library_startup_does_not_create_missing_or_replace_invalid_files() {
        let dir = std::env::temp_dir().join(format!("kf-recent-startup-{}", PersonId::new()));
        std::fs::create_dir(&dir).unwrap();
        struct Cleanup(PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let _cleanup = Cleanup(dir.clone());
        let config = dir.join("test.toml");
        let settings =
            "database_path = 'unused.db'\nbackup_on_open = false\nbackup_on_close = false\nautomatic_backup_minutes = 0\nmax_backups = 10\nlog_level = 'warn'\n";
        std::fs::write(&config, settings).unwrap();
        let missing = dir.join("missing.db");
        let invalid = dir.join("invalid.db");
        std::fs::write(&invalid, b"unrelated file").unwrap();
        let valid = dir.join("valid.db");
        let mut cfg = Config::load(&config).unwrap();
        cfg.database_path = valid.clone();
        let library = Application::open_desktop(cfg).unwrap();
        let person = library
            .add_person(Some("Valid"), None, Sex::Unknown, None)
            .unwrap();
        drop(library);
        let mut ui = KinforgeApp::new();
        ui.startup_config = Some(config.clone());
        for path in [&missing, &invalid] {
            ui.db_path_str = path.display().to_string();
            ui.open_db_mode(true);
            assert!(ui.app.is_none());
            assert!(ui.open_error.is_some());
        }
        assert!(!missing.exists());
        assert_eq!(std::fs::read(&invalid).unwrap(), b"unrelated file");
        ui.db_path_str = valid.display().to_string();
        ui.open_db_mode(true);
        assert_eq!(ui.people, vec![person]);
        assert!(ui.open_error.is_none());
        assert_eq!(std::fs::read_to_string(&config).unwrap(), settings);
    }

    #[test]
    fn library_switch_dialog_accepts_pointer_input_and_clears_widget_memory() {
        let dir = std::env::temp_dir().join(format!("kf-switch-dialog-{}", PersonId::new()));
        std::fs::create_dir(&dir).unwrap();
        struct Cleanup(PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let _cleanup = Cleanup(dir.clone());
        let cfg = Config {
            database_path: dir.join("first.db"),
            backup_on_open: false,
            backup_on_close: false,
            automatic_backup_minutes: 0,
            ..Default::default()
        };
        let first = Application::open_desktop(cfg.clone()).unwrap();
        let a = first
            .add_person(Some("First"), None, Sex::Unknown, None)
            .unwrap();
        let mut target_cfg = cfg;
        target_cfg.database_path = dir.join("second.db");
        let second = Application::open_desktop(target_cfg).unwrap();
        let b = second
            .add_person(Some("Second"), None, Sex::Unknown, None)
            .unwrap();
        let target = second.config.database_path.clone();
        drop(second);
        let mut app = KinforgeApp::new();
        app.db_path_str = first.config.database_path.display().to_string();
        app.app = Some(first);
        app.refresh_people();
        let ctx = egui::Context::default();
        apply_desktop_style(&ctx);
        let size = egui::vec2(900., 600.);
        click(&ctx, &mut app, size, "library:switch");
        assert!(app.library_dialog);
        app.library_target = dir.join("missing.db").display().to_string();
        click(&ctx, &mut app, size, "library:confirm");
        assert!(app.library_dialog);
        assert!(app.library_error.is_some());
        assert_eq!(app.people, vec![a]);
        app.library_target = target.display().to_string();
        let preference = dir.join("recent.json");
        app.recent_history_path = Some(preference.clone());
        assert!(!preference.exists());
        click(&ctx, &mut app, size, "library:remember");
        assert!(app.remember_recent_libraries);
        assert!(recent_libraries::load(&preference).unwrap().is_some());
        let key = egui::Id::new("old-library-private-widget-state");
        ctx.data_mut(|data| data.insert_temp(key, "Old private draft".to_string()));
        let renderer = egui::Id::new("kinforge-native-gl");
        ctx.data_mut(|data| data.insert_temp(renderer, true));
        click(&ctx, &mut app, size, "library:confirm");
        for _ in 0..3 {
            frame(&ctx, &mut app, size, vec![]);
        }
        assert_eq!(app.people, vec![b]);
        assert!(app.library_switch.is_none());
        assert!(!app.library_dialog);
        assert!(ctx.data(|data| data.get_temp::<String>(key)).is_none());
        assert_eq!(ctx.data(|data| data.get_temp::<bool>(renderer)), Some(true));
        assert_eq!(app.app.as_ref().unwrap().config.database_path, target);
        let mut restarted = KinforgeApp::new();
        restarted.recent_history_path = Some(preference.clone());
        restarted.load_recent_history();
        assert!(restarted.remember_recent_libraries);
        assert_eq!(restarted.recent_libraries.len(), 2);
        assert_eq!(restarted.recent_libraries[0], target);
        assert_eq!(
            restarted.recent_libraries[1],
            dir.join("first.db").canonicalize().unwrap()
        );
        assert!(restarted.app.is_none());
        click(&ctx, &mut app, size, "library:switch");
        click(&ctx, &mut app, size, "library:forget");
        assert!(app.recent_libraries.is_empty());
        assert_eq!(
            recent_libraries::load(&preference).unwrap(),
            Some(Vec::new())
        );
        click(&ctx, &mut app, size, "library:remember");
        assert!(!app.remember_recent_libraries);
        assert_eq!(recent_libraries::load(&preference).unwrap(), None);
        assert!(dir.join("first.db").exists());
        assert!(dir.join("second.db").exists());
    }

    #[test]
    fn research_search_opens_exact_profile_at_compact_window_size() {
        let mut app = KinforgeApp::new();
        let library = Application::open_in_memory().unwrap();
        let person = library
            .add_person(
                Some("Synthetic"),
                Some("Searchnavigation"),
                Sex::Unknown,
                None,
            )
            .unwrap();
        app.app = Some(library);
        app.refresh_people();
        app.current_tab = Tab::Research;
        app.people_search = "Unrelated stale filter".into();
        let ctx = egui::Context::default();
        apply_desktop_style(&ctx);
        let size = egui::vec2(900., 600.);
        click(&ctx, &mut app, size, "library-search");
        app.fulltext.query = "Searchnavigation".into();
        click(&ctx, &mut app, size, "Search library");
        assert_eq!(app.fulltext.page.as_ref().unwrap().total, 1);
        click(&ctx, &mut app, size, "search-hit:0");
        assert_eq!(app.current_tab, Tab::People);
        assert_eq!(app.selected_person_id, Some(person.id));
        assert!(app.people_search.is_empty());
    }

    #[test]
    fn settings_scale_controls_save_and_restore_preference() {
        let mut app = KinforgeApp::new();
        app.app = Some(Application::open_in_memory().unwrap());
        app.current_tab = Tab::Settings;
        let dir =
            std::env::temp_dir().join(format!("kinforge-settings-scale-ui-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        app.appearance_path = Some(dir.join("desktop-appearance"));
        let ctx = egui::Context::default();
        apply_desktop_style(&ctx);
        let size = egui::vec2(1440., 960.);
        click(&ctx, &mut app, size, "Compact");
        assert_eq!(app.interface_scale, InterfaceScale::Compact);
        assert_eq!(
            InterfaceScale::load(&dir.join("desktop-scale")).unwrap(),
            InterfaceScale::Compact
        );
        click(&ctx, &mut app, size, "Standard");
        assert_eq!(app.interface_scale, InterfaceScale::Standard);
        assert_eq!(
            InterfaceScale::load(&dir.join("desktop-scale")).unwrap(),
            InterfaceScale::Standard
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn research_search_opens_exact_event_and_preserves_other_records() {
        let mut app = KinforgeApp::new();
        let library = Application::open_in_memory().unwrap();
        let p = library
            .add_person(Some("Synthetic"), Some("Eventowner"), Sex::Unknown, None)
            .unwrap();
        let first = library
            .add_event(
                p.id.clone(),
                EventType::Birth,
                None,
                None,
                Some("Distincteventfragment"),
            )
            .unwrap();
        let second = library
            .add_event(
                p.id.clone(),
                EventType::Death,
                None,
                None,
                Some("Differentfragment"),
            )
            .unwrap();
        app.app = Some(library);
        app.refresh_people();
        app.current_tab = Tab::Research;
        app.show_fulltext = true;
        let ctx = egui::Context::default();
        apply_desktop_style(&ctx);
        let size = egui::vec2(1440., 960.);
        app.fulltext.query = "Distincteventfragment".into();
        click(&ctx, &mut app, size, "Search library");
        assert_eq!(app.fulltext.page.as_ref().unwrap().total, 1);
        click(&ctx, &mut app, size, "search-hit:0");
        assert_eq!(app.current_tab, Tab::People);
        assert_eq!(app.selected_person_id, Some(p.id.clone()));
        assert_eq!(app.edit_event.as_ref().unwrap().original.id, first.id);
        assert_eq!(
            app.app.as_ref().unwrap().get_event(&first.id).unwrap(),
            first
        );
        assert_eq!(
            app.app.as_ref().unwrap().get_event(&second.id).unwrap(),
            second
        );
    }

    #[test]
    fn library_navigation_preserves_all_blocked_editor_drafts_and_clears_recovered_error() {
        use fulltext_workspace::Action;
        let mut ui = KinforgeApp::new();
        let library = Application::open_in_memory().unwrap();
        let a = library
            .add_person(Some("Synthetic"), Some("Alpha"), Sex::Unknown, None)
            .unwrap();
        let b = library
            .add_person(Some("Synthetic"), Some("Beta"), Sex::Unknown, None)
            .unwrap();
        let ea = library
            .add_event(a.id.clone(), EventType::Birth, None, None, None)
            .unwrap();
        let eb = library
            .add_event(b.id.clone(), EventType::Death, None, None, None)
            .unwrap();
        let sa = library
            .add_source("Synthetic first", None, None, None, None, None)
            .unwrap();
        let sb = library
            .add_source("Synthetic second", None, None, None, None, None)
            .unwrap();
        let pa = library
            .add_place("Synthetic first place", None, None, None)
            .unwrap();
        let pb = library
            .add_place("Synthetic second place", None, None, None)
            .unwrap();
        ui.app = Some(library);
        ui.refresh_people();
        ui.refresh_sources();
        ui.selected_person_id = Some(a.id.clone());
        ui.current_tab = Tab::Research;

        ui.edit_event = Some(EventEdit::new(ea.clone()));
        ui.edit_event.as_mut().unwrap().draft.notes = Some("Unsaved event draft".into());
        ui.navigate_fulltext(Action::Event(eb.clone()));
        assert_eq!(ui.current_tab, Tab::Research);
        assert_eq!(ui.selected_person_id, Some(a.id.clone()));
        assert_eq!(ui.edit_event.as_ref().unwrap().original, ea);
        assert_eq!(
            ui.edit_event.as_ref().unwrap().draft.notes.as_deref(),
            Some("Unsaved event draft")
        );
        assert!(ui
            .fulltext
            .error
            .as_deref()
            .unwrap()
            .contains("event editor"));
        ui.edit_event = None;
        ui.navigate_fulltext(Action::Event(eb.clone()));
        assert_eq!(ui.current_tab, Tab::People);
        assert_eq!(ui.selected_person_id, Some(b.id));
        assert_eq!(ui.edit_event.as_ref().unwrap().original, eb);
        assert!(ui.fulltext.error.is_none());
        ui.edit_event = None;

        ui.current_tab = Tab::Research;
        ui.selected_source = Some(sa.id.clone());
        ui.source_edit = Some(SourceEdit::new(Some(sa.clone())));
        ui.source_edit.as_mut().unwrap().draft.title = "Unsaved source draft".into();
        ui.navigate_fulltext(Action::Source(sb.id.clone()));
        assert_eq!(ui.current_tab, Tab::Research);
        assert_eq!(ui.selected_source, Some(sa.id.clone()));
        assert_eq!(
            ui.source_edit.as_ref().unwrap().original.as_ref(),
            Some(&sa)
        );
        assert_eq!(
            ui.source_edit.as_ref().unwrap().draft.title,
            "Unsaved source draft"
        );
        assert!(ui
            .fulltext
            .error
            .as_deref()
            .unwrap()
            .contains("source editor"));
        ui.source_edit = None;
        ui.navigate_fulltext(Action::Source(sb.id.clone()));
        assert_eq!(ui.current_tab, Tab::Sources);
        assert_eq!(ui.selected_source, Some(sb.id));
        assert!(ui.fulltext.error.is_none());

        ui.current_tab = Tab::Research;
        ui.place_edit = Some(PlaceEdit::new(Some(pa.clone())));
        ui.place_edit.as_mut().unwrap().draft.name = "Unsaved place draft".into();
        ui.navigate_fulltext(Action::Place(pb.clone()));
        assert_eq!(ui.current_tab, Tab::Research);
        assert_eq!(ui.place_edit.as_ref().unwrap().original.as_ref(), Some(&pa));
        assert_eq!(
            ui.place_edit.as_ref().unwrap().draft.name,
            "Unsaved place draft"
        );
        assert!(ui
            .fulltext
            .error
            .as_deref()
            .unwrap()
            .contains("place editor"));
        ui.place_edit = None;
        ui.navigate_fulltext(Action::Place(pb.clone()));
        assert_eq!(ui.current_tab, Tab::Places);
        assert_eq!(ui.place_edit.as_ref().unwrap().original.as_ref(), Some(&pb));
        assert!(ui.fulltext.error.is_none());

        let library = ui.app.as_ref().unwrap();
        assert_eq!(library.get_event(&ea.id).unwrap(), ea);
        assert_eq!(library.get_event(&eb.id).unwrap(), eb);
        assert_eq!(library.get_source(&sa.id).unwrap(), sa);
        assert_eq!(library.get_place(&pa.id).unwrap(), pa);
    }

    #[test]
    fn relationship_edit_picker_and_removal_preserve_exact_record_identity() {
        let mut app = KinforgeApp::new();
        let library = Application::open_in_memory().unwrap();
        let focal = library
            .add_person(Some("Focal"), Some("Example"), Sex::Unknown, None)
            .unwrap();
        let a = library
            .add_person(Some("Alex"), Some("Example"), Sex::Unknown, None)
            .unwrap();
        let b = library
            .add_person(Some("Alex"), Some("Example"), Sex::Unknown, None)
            .unwrap();
        let original = library
            .add_relationship(
                RelationshipType::ParentChild,
                focal.id.clone(),
                a.id.clone(),
                Some("Evidence"),
            )
            .unwrap();
        app.app = Some(library);
        app.refresh_people();
        app.selected_person_id = Some(focal.id.clone());
        app.refresh_selected_person();
        app.current_tab = Tab::People;
        app.edit_relationship = Some((original.clone(), original.clone()));
        app.edit_rel_search[1] = "example alex".into();
        let ctx = egui::Context::default();
        apply_desktop_style(&ctx);
        let size = egui::vec2(1440., 960.);
        click(&ctx, &mut app, size, "rel_second");
        assert!(!ACTION_RECTS.with(|r| r
            .borrow()
            .contains_key(&format!("rel_second:{}", focal.id.as_str()))));
        click(
            &ctx,
            &mut app,
            size,
            &format!("rel_second:{}", b.id.as_str()),
        );
        click(&ctx, &mut app, size, "Save relationship");
        let revised = app
            .app
            .as_ref()
            .unwrap()
            .get_relationship(&original.id)
            .unwrap();
        assert_eq!(revised.person2_id, b.id);
        assert_eq!(revised.notes, original.notes);
        app.delete_relationship = Some(original.clone());
        click(&ctx, &mut app, size, "Confirm removal");
        assert_eq!(
            app.app
                .as_ref()
                .unwrap()
                .get_relationship(&original.id)
                .unwrap(),
            revised
        );
        assert!(app.status_msg.contains("changed"));
        app.delete_relationship = Some(revised);
        click(&ctx, &mut app, size, "Confirm removal");
        let lib = app.app.as_ref().unwrap();
        assert!(lib.get_relationship(&original.id).is_err());
        assert_eq!(lib.get_person(&a.id).unwrap(), a);
        assert_eq!(lib.get_person(&b.id).unwrap(), b);
        assert_eq!(lib.get_person(&focal.id).unwrap(), focal);
    }

    #[test]
    fn relationship_picker_filters_and_saves_selected_record_not_same_named_person() {
        let mut app = KinforgeApp::new();
        let library = Application::open_in_memory().unwrap();
        let focal = library
            .add_person(Some("Focal"), Some("Example"), Sex::Unknown, None)
            .unwrap();
        let a = library
            .add_person(Some("Alex"), Some("Example"), Sex::Unknown, None)
            .unwrap();
        let b = library
            .add_person(Some("Alex"), Some("Example"), Sex::Unknown, None)
            .unwrap();
        app.app = Some(library);
        app.refresh_people();
        app.selected_person_id = Some(focal.id.clone());
        app.refresh_selected_person();
        app.current_tab = Tab::People;
        app.relationship_owner = Some(focal.id.clone());
        app.show_add_relationship = true;
        app.rel_type_str = "ParentChild".into();
        app.rel_reverse = true;
        app.relationship_search = "example alex".into();
        let ctx = egui::Context::default();
        apply_desktop_style(&ctx);
        let size = egui::vec2(1440., 960.);
        click(&ctx, &mut app, size, "relationship-person-picker");
        let key = format!("relationship-person:{}", b.id.as_str());
        assert!(ACTION_RECTS.with(|r| r
            .borrow()
            .contains_key(&format!("relationship-person:{}", a.id.as_str()))));
        assert!(!ACTION_RECTS.with(|r| r
            .borrow()
            .contains_key(&format!("relationship-person:{}", focal.id.as_str()))));
        click(&ctx, &mut app, size, &key);
        assert_eq!(app.rel_person2_id_str, b.id.as_str());
        click(&ctx, &mut app, size, "save-new-relationship");
        assert!(!app.show_add_relationship);
        let saved = app
            .app
            .as_ref()
            .unwrap()
            .list_relationships_for_person(&focal.id)
            .unwrap();
        assert_eq!(saved.len(), 1);
        assert_eq!(saved[0].person1_id, b.id);
        assert_eq!(saved[0].person2_id, focal.id);
    }

    #[test]
    fn settings_reset_repairs_invalid_preferences_and_failed_save_keeps_active_values() {
        let mut app = KinforgeApp::new();
        app.app = Some(Application::open_in_memory().unwrap());
        app.current_tab = Tab::Settings;
        let dir =
            std::env::temp_dir().join(format!("kinforge-settings-reset-ui-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let theme = dir.join("desktop-appearance");
        let scale = dir.join("desktop-scale");
        std::fs::write(&theme, "invalid").unwrap();
        std::fs::write(&scale, "invalid").unwrap();
        app.appearance_path = Some(theme.clone());
        let ctx = egui::Context::default();
        apply_desktop_style(&ctx);
        let size = egui::vec2(1440., 960.);
        click(&ctx, &mut app, size, "Reset theme");
        assert_eq!(Appearance::load(&theme).unwrap(), Appearance::Dark);
        click(&ctx, &mut app, size, "Reset interface size");
        assert_eq!(
            InterfaceScale::load(&scale).unwrap(),
            InterfaceScale::Standard
        );
        click(&ctx, &mut app, size, "Light");
        assert_eq!(Appearance::load(&theme).unwrap(), Appearance::Light);
        assert_eq!(app.appearance, Appearance::Light);
        let blocked = dir.join("blocked");
        std::fs::write(&blocked, "not a directory").unwrap();
        app.appearance_path = Some(blocked.join("desktop-appearance"));
        click(&ctx, &mut app, size, "Reset theme");
        assert_eq!(app.appearance, Appearance::Light);
        assert!(app.appearance_status.contains("not changed"));
        click(&ctx, &mut app, size, "Large");
        assert_eq!(app.interface_scale, InterfaceScale::Standard);
        assert!(app.scale_status.contains("not changed"));
        assert_eq!(Appearance::load(&theme).unwrap(), Appearance::Light);
        assert_eq!(
            InterfaceScale::load(&scale).unwrap(),
            InterfaceScale::Standard
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn evidence_comparison_routes_exact_source_and_never_merges_assertions() {
        let app = Application::open_in_memory().unwrap();
        let person = app
            .add_person(Some("Test"), Some("Individual"), Sex::Unknown, None)
            .unwrap();
        let a = app
            .add_source("Test original", None, None, None, None, None)
            .unwrap();
        let b = app
            .add_source("Test duplicate", None, None, None, None, None)
            .unwrap();
        let mut first = EvidenceClaim::new(person.id.clone(), a.id.clone());
        first.field = "Mother".into();
        first.proposed_value = "Reading A".into();
        let first = app.create_claim(first).unwrap();
        let mut second = EvidenceClaim::new(person.id.clone(), b.id.clone());
        second.field = "Mother".into();
        second.proposed_value = "Reading B".into();
        let second = app.create_claim(second).unwrap();
        let mut ui = KinforgeApp::new();
        ui.app = Some(app);
        ui.refresh_people();
        ui.refresh_sources();
        ui.current_tab = Tab::Evidence;
        let ctx = egui::Context::default();
        let size = egui::vec2(1440., 960.);
        click(&ctx, &mut ui, size, "Compare evidence");
        assert!(ui.evidence_compare);
        frame(&ctx, &mut ui, size, vec![]);
        ACTION_RECTS.with(|r| {
            assert!(r
                .borrow()
                .contains_key(&format!("compare-documents:{}", first.id)));
            assert!(r
                .borrow()
                .contains_key(&format!("compare-documents:{}", second.id)));
        });
        click(
            &ctx,
            &mut ui,
            size,
            &format!("compare-documents:{}", second.id),
        );
        assert_eq!(ui.current_tab, Tab::Media);
        assert_eq!(ui.app.as_ref().unwrap().list_claims().unwrap().len(), 2);
        assert!(ui
            .app
            .as_ref()
            .unwrap()
            .list_claims()
            .unwrap()
            .contains(&first));
        assert!(ui
            .app
            .as_ref()
            .unwrap()
            .list_claims()
            .unwrap()
            .contains(&second));
    }

    #[test]
    fn elapsed_backup_label_uses_actual_duration_without_a_deadline() {
        use std::time::Duration;
        assert_eq!(format_elapsed_backup(Duration::ZERO), "Elapsed: 0:00");
        assert_eq!(
            format_elapsed_backup(Duration::from_secs(41)),
            "Elapsed: 0:41"
        );
        assert_eq!(
            format_elapsed_backup(Duration::from_secs(65)),
            "Elapsed: 1:05"
        );
        assert_eq!(
            format_elapsed_backup(Duration::from_secs(3601)),
            "Elapsed: 60:01"
        );
    }

    #[test]
    fn workspace_shortcuts_use_real_input_events_and_respect_editors() {
        let mut ui = KinforgeApp::new();
        ui.app = Some(Application::open_in_memory().unwrap());
        let ctx = egui::Context::default();
        apply_desktop_style(&ctx);
        let size = egui::vec2(1440., 960.);
        let key = |key| egui::Event::Key {
            key,
            physical_key: Some(key),
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::CTRL,
        };
        frame(&ctx, &mut ui, size, vec![]);
        assert_eq!(ui.current_tab, Tab::People);
        frame(&ctx, &mut ui, size, vec![key(egui::Key::PageDown)]);
        assert_eq!(ui.current_tab, Tab::FamilyTree);
        frame(&ctx, &mut ui, size, vec![key(egui::Key::PageUp)]);
        assert_eq!(ui.current_tab, Tab::People);
        ui.show_add_person = true;
        frame(&ctx, &mut ui, size, vec![key(egui::Key::PageDown)]);
        assert_eq!(ui.current_tab, Tab::People);
        assert!(ui.show_add_person);
        ui.show_add_person = false;
        ui.proof_workspace.open();
        frame(&ctx, &mut ui, size, vec![key(egui::Key::PageDown)]);
        assert_eq!(ui.current_tab, Tab::People);
    }

    #[test]
    fn large_people_list_renders_only_visible_rows_and_searches_entire_library() {
        let mut app = KinforgeApp::new();
        app.app = Some(Application::open_in_memory().unwrap());
        app.current_tab = Tab::People;
        app.people = (0..10_000)
            .map(|i| {
                let mut person = Person::new(Sex::Unknown);
                person.names.push(PersonName {
                    given: Some(format!("Given{i:05}")),
                    surname: Some("Synthetic long surname for viewport testing".into()),
                    name_type: NameType::Birth,
                    prefix: None,
                    suffix: None,
                });
                person
            })
            .collect();
        let last = app.people.last().unwrap().id.clone();
        let ctx = egui::Context::default();
        apply_desktop_style(&ctx);
        let size = egui::vec2(900., 600.);
        for _ in 0..3 {
            frame(&ctx, &mut app, size, vec![]);
        }
        let rendered = ACTION_RECTS.with(|r| {
            r.borrow()
                .keys()
                .filter(|k| k.starts_with("person:"))
                .count()
        });
        assert!(rendered > 0 && rendered < 50, "rendered {rendered} rows");
        assert!(!ACTION_RECTS.with(|r| r.borrow().contains_key(&format!("person:{last}"))));
        app.people_search = "Given09999".into();
        for _ in 0..3 {
            frame(&ctx, &mut app, size, vec![]);
        }
        assert!(ACTION_RECTS.with(|r| r.borrow().contains_key(&format!("person:{last}"))));
        assert_eq!(
            ACTION_RECTS.with(|r| r
                .borrow()
                .keys()
                .filter(|k| k.starts_with("person:"))
                .count()),
            1
        );
    }

    #[test]
    fn workspace_rail_exposes_accessibility_names_and_selected_state() {
        let mut app = KinforgeApp::new();
        app.app = Some(Application::open_in_memory().unwrap());
        let ctx = egui::Context::default();
        apply_desktop_style(&ctx);
        ctx.enable_accesskit();
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1440., 960.),
            )),
            ..Default::default()
        };
        let output = ctx.run_ui(input, |root| app.render(root));
        let update = output
            .platform_output
            .accesskit_update
            .expect("accessibility tree");
        for (_, group) in WORKSPACE_GROUPS {
            for (_, label) in *group {
                assert!(
                    update
                        .nodes
                        .iter()
                        .any(|(_, node)| node.label() == Some(*label) && node.toggled().is_some()),
                    "missing selectable accessibility node: {label}"
                );
            }
        }
    }

    #[test]
    fn workspace_navigation_cycles_in_visible_order_without_duplicates() {
        let expected = [
            Tab::People,
            Tab::FamilyTree,
            Tab::Geography,
            Tab::Places,
            Tab::Research,
            Tab::Evidence,
            Tab::Sources,
            Tab::Media,
            Tab::Tasks,
            Tab::Reports,
            Tab::ImportExport,
            Tab::Settings,
        ];
        for (index, &tab) in expected.iter().enumerate() {
            assert_eq!(tab.adjacent(false), expected[(index + 1) % expected.len()]);
            assert_eq!(
                tab.adjacent(true),
                expected[(index + expected.len() - 1) % expected.len()]
            );
        }
    }

    #[test]
    fn styled_tree_inspector_navigates_to_focal_evidence_and_profile() {
        let app = Application::open_in_memory().unwrap();
        let person = app
            .add_person(Some("Research"), Some("Subject"), Sex::Unknown, None)
            .unwrap();
        let mut ui = KinforgeApp::new();
        ui.app = Some(app);
        ui.refresh_people();
        ui.selected_person_id = Some(person.id.clone());
        ui.refresh_selected_person();
        ui.current_tab = Tab::FamilyTree;
        let ctx = egui::Context::default();
        apply_desktop_style(&ctx);
        let size = egui::vec2(1400., 900.);
        click(&ctx, &mut ui, size, "Evidence and assertions");
        assert_eq!(ui.current_tab, Tab::Evidence);
        assert!(ui.claim_person_only);
        assert_eq!(ui.selected_person_id, Some(person.id.clone()));
        click(&ctx, &mut ui, size, "tab:FamilyTree");
        click(&ctx, &mut ui, size, "Open individual profile");
        assert_eq!(ui.current_tab, Tab::People);
        assert_eq!(ui.selected_person_id, Some(person.id));
        assert_eq!(ui.app.as_ref().unwrap().list_people().unwrap().len(), 1);
    }

    #[test]
    fn immersive_visual_workspace_can_enter_and_exit_at_minimum_size() {
        let mut ui = KinforgeApp::new();
        let app = Application::open_in_memory().unwrap();
        app.add_person(Some("Example"), None, Sex::Unknown, None)
            .unwrap();
        ui.app = Some(app);
        ui.refresh_people();
        let ctx = egui::Context::default();
        apply_desktop_style(&ctx);
        let size = egui::vec2(900., 600.);
        for tab in [Tab::FamilyTree, Tab::Geography] {
            click(&ctx, &mut ui, size, &format!("tab:{tab:?}"));
            click(&ctx, &mut ui, size, "workspace:immersive");
            assert!(ui.immersive_workspace);
            click(&ctx, &mut ui, size, "workspace:immersive");
            assert!(!ui.immersive_workspace);
        }
        click(&ctx, &mut ui, size, "tab:People");
        assert_eq!(ui.current_tab, Tab::People);
        assert!(!ui.immersive_workspace);
    }

    #[test]
    fn family_tool_panels_toggle_without_leaving_workspace() {
        let mut ui = KinforgeApp::new();
        let app = Application::open_in_memory().unwrap();
        app.add_person(Some("Example"), None, Sex::Unknown, None)
            .unwrap();
        ui.app = Some(app);
        ui.refresh_people();
        let ctx = egui::Context::default();
        apply_desktop_style(&ctx);
        let size = egui::vec2(900., 600.);
        click(&ctx, &mut ui, size, "tab:FamilyTree");
        for (key, expected) in [
            ("tree:path", (true, false, false)),
            ("tree:export", (false, true, false)),
            ("tree:legend", (false, false, true)),
        ] {
            click(&ctx, &mut ui, size, key);
            assert_eq!(ui.family_tree.panel_visibility(), expected);
            click(&ctx, &mut ui, size, key);
            assert_eq!(ui.family_tree.panel_visibility(), (false, false, false));
        }
        assert_eq!(ui.current_tab, Tab::FamilyTree);
    }
    #[test]
    fn geographic_panels_toggle_without_leaving_workspace() {
        let mut ui = KinforgeApp::new();
        ui.app = Some(Application::open_in_memory().unwrap());
        ui.refresh_people();
        let ctx = egui::Context::default();
        apply_desktop_style(&ctx);
        let size = egui::vec2(900., 600.);
        click(&ctx, &mut ui, size, "tab:Geography");
        assert_eq!(ui.geography.panel_visibility(), (false, false));
        click(&ctx, &mut ui, size, "geo:controls");
        assert_eq!(ui.geography.panel_visibility(), (true, false));
        click(&ctx, &mut ui, size, "geo:controls");
        assert_eq!(ui.geography.panel_visibility(), (false, false));
        click(&ctx, &mut ui, size, "geo:locations");
        assert_eq!(ui.geography.panel_visibility(), (false, true));
        click(&ctx, &mut ui, size, "geo:locations");
        assert_eq!(ui.geography.panel_visibility(), (false, false));
        assert_eq!(ui.current_tab, Tab::Geography);
    }
    #[test]
    fn source_search_matches_metadata_across_fields() {
        let mut source = Source::new("Census household");
        source.repository = Some("National Archives".into());
        source.year = Some(1900);
        source.notes = Some("Bloomfield Newport".into());
        assert!(source_matches(&source, "archives 1900 newport"));
        assert!(source_matches(&source, "census bloomfield"));
        assert!(source_matches(&source, ""));
        assert!(!source_matches(&source, "archives 1940"));
    }
    #[test]
    fn exchange_workspace_saves_and_restores_complete_native_library() {
        struct Temp(PathBuf);
        impl Drop for Temp {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let temp =
            Temp(std::env::temp_dir().join(format!("kf-native-exchange-{}", PersonId::new())));
        std::fs::create_dir(&temp.0).unwrap();
        let app = Application::open_desktop(Config {
            database_path: temp.0.join("live.db"),
            backup_on_open: false,
            backup_on_close: false,
            automatic_backup_minutes: 0,
            ..Default::default()
        })
        .unwrap();
        let person = app
            .add_person(Some("Synthetic"), Some("Archive"), Sex::Unknown, None)
            .unwrap();
        let mut ui = KinforgeApp::new();
        ui.app = Some(app);
        ui.refresh_people();
        ui.current_tab = Tab::ImportExport;
        let ctx = egui::Context::default();
        apply_desktop_style(&ctx);
        let size = egui::vec2(1440., 960.);
        let copy = temp.0.join("complete.db");
        let restored = temp.0.join("restored.db");
        ui.backup_destination = copy.display().to_string();
        click(&ctx, &mut ui, size, "native-archive:save");
        let wait = |ui: &mut KinforgeApp| {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            while ui.backup_job.is_some() {
                if let Some(result) = ui.finish_backup_job() {
                    result.unwrap();
                }
                assert!(std::time::Instant::now() < deadline);
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        };
        wait(&mut ui);
        assert!(copy.is_file());
        let bytes = std::fs::read(&copy).unwrap();
        ui.backup_source = copy.display().to_string();
        ui.backup_destination = restored.display().to_string();
        click(&ctx, &mut ui, size, "native-archive:restore");
        wait(&mut ui);
        let app = Application::open_desktop(Config {
            database_path: restored,
            backup_on_open: false,
            backup_on_close: false,
            automatic_backup_minutes: 0,
            ..Default::default()
        })
        .unwrap();
        assert_eq!(app.get_person(&person.id).unwrap(), person);
        assert_eq!(std::fs::read(&copy).unwrap(), bytes);
        assert_eq!(
            ui.app.as_ref().unwrap().get_person(&person.id).unwrap(),
            person
        );
    }

    #[test]
    fn complete_window_tab_navigation_at_default_and_minimum_sizes() {
        for size in [egui::vec2(1200., 800.), egui::vec2(900., 600.)] {
            let mut ui = KinforgeApp::new();
            let app = Application::open_in_memory().unwrap();
            app.add_person(Some("Synthetic"), Some("Ancestor"), Sex::Unknown, None)
                .unwrap();
            ui.app = Some(app);
            ui.refresh_people();
            ui.refresh_sources();
            let ctx = egui::Context::default();
            apply_desktop_style(&ctx);
            for tab in [
                Tab::Sources,
                Tab::Media,
                Tab::Places,
                Tab::Tasks,
                Tab::Evidence,
                Tab::Reports,
                Tab::ImportExport,
                Tab::Settings,
                Tab::FamilyTree,
                Tab::Research,
                Tab::Geography,
                Tab::People,
            ] {
                click(&ctx, &mut ui, size, &format!("tab:{tab:?}"));
                assert_eq!(ui.current_tab, tab, "tab failed at {size:?}");
                assert_eq!(ui.app.as_ref().unwrap().list_people().unwrap().len(), 1);
            }
        }
    }

    #[test]
    fn profile_dossier_opens_exact_person_assertion_without_modifying_records() {
        let app = Application::open_in_memory().unwrap();
        let a = app.add_person(Some("A"), None, Sex::Unknown, None).unwrap();
        let b = app.add_person(Some("B"), None, Sex::Unknown, None).unwrap();
        let source = app
            .add_source("Register", None, None, None, None, None)
            .unwrap();
        let mut first = EvidenceClaim::new(a.id.clone(), source.id.clone());
        first.field = "Mother".into();
        first.proposed_value = "Recorded name".into();
        let first = app.create_claim(first).unwrap();
        let mut second = EvidenceClaim::new(b.id.clone(), source.id);
        second.field = "Mother".into();
        second.proposed_value = "Other name".into();
        let second = app.create_claim(second).unwrap();
        let mut ui = KinforgeApp::new();
        ui.app = Some(app);
        ui.refresh_people();
        ui.refresh_sources();
        ui.selected_person_id = Some(a.id.clone());
        ui.refresh_selected_person();
        let ctx = egui::Context::default();
        let size = egui::vec2(1400., 1000.);
        click(&ctx, &mut ui, size, "dossier-evidence");
        frame(&ctx, &mut ui, size, vec![]);
        ACTION_RECTS.with(|r| {
            assert!(r
                .borrow()
                .contains_key(&format!("dossier-claim:{}", first.id)));
            assert!(!r
                .borrow()
                .contains_key(&format!("dossier-claim:{}", second.id)));
        });
        click(&ctx, &mut ui, size, &format!("dossier-claim:{}", first.id));
        assert_eq!(
            ui.claim_edit.as_ref().map(|(_, draft)| &draft.id),
            Some(&first.id)
        );
        assert_eq!(ui.app.as_ref().unwrap().list_claims().unwrap().len(), 2);
        assert_eq!(ui.selected_person_id, Some(a.id));
    }

    #[test]
    fn profile_links_scope_evidence_and_tasks_to_selected_person() {
        let app = Application::open_in_memory().unwrap();
        let a = app.add_person(Some("A"), None, Sex::Unknown, None).unwrap();
        let b = app.add_person(Some("B"), None, Sex::Unknown, None).unwrap();
        let source = app
            .add_source("Test register", None, None, None, None, None)
            .unwrap();
        let mut first = EvidenceClaim::new(a.id.clone(), source.id.clone());
        first.field = "Birth date".into();
        first.proposed_value = "1800".into();
        let first = app.create_claim(first).unwrap();
        let mut second = EvidenceClaim::new(b.id.clone(), source.id.clone());
        second.field = "Birth date".into();
        second.proposed_value = "1900".into();
        let second = app.create_claim(second).unwrap();
        let first_task = app
            .add_task("First review", Some(a.id.clone()), TaskPriority::High, None)
            .unwrap();
        let second_task = app
            .add_task(
                "Second review",
                Some(b.id.clone()),
                TaskPriority::High,
                None,
            )
            .unwrap();
        let mut ui = KinforgeApp::new();
        ui.app = Some(app);
        ui.refresh_people();
        ui.refresh_sources();
        ui.selected_person_id = Some(a.id.clone());
        ui.refresh_selected_person();
        let ctx = egui::Context::default();
        let size = egui::vec2(1200.0, 800.0);
        click(&ctx, &mut ui, size, "Person evidence");
        assert_eq!(ui.current_tab, Tab::Evidence);
        assert!(ui.claim_person_only);
        frame(&ctx, &mut ui, size, vec![]);
        ACTION_RECTS.with(|r| {
            let r = r.borrow();
            assert!(r.contains_key(&format!("claim-documents:{}", first.id)));
            assert!(!r.contains_key(&format!("claim-documents:{}", second.id)));
        });
        click(
            &ctx,
            &mut ui,
            size,
            &format!("claim-documents:{}", first.id),
        );
        assert_eq!(ui.current_tab, Tab::Media);
        click(&ctx, &mut ui, size, "tab:People");
        click(&ctx, &mut ui, size, "Person research tasks");
        assert_eq!(ui.current_tab, Tab::Tasks);
        assert!(ui.task_person_only);
        frame(&ctx, &mut ui, size, vec![]);
        ACTION_RECTS.with(|r| {
            let r = r.borrow();
            assert!(r.contains_key(&format!("task-row:{}", first_task.id)));
            assert!(!r.contains_key(&format!("task-row:{}", second_task.id)));
        });
        let app = ui.app.as_ref().unwrap();
        assert_eq!(app.list_claims().unwrap().len(), 2);
        assert_eq!(app.list_tasks().unwrap().len(), 2);
    }

    #[test]
    fn contextual_relative_profile_creates_exact_relationship_without_inference() {
        let app = Application::open_in_memory().unwrap();
        let anchor = app
            .add_person(Some("Same"), Some("Name"), Sex::Unknown, None)
            .unwrap();
        let other = app
            .add_person(Some("Same"), Some("Name"), Sex::Unknown, None)
            .unwrap();
        let mut ui = KinforgeApp::new();
        ui.app = Some(app);
        ui.refresh_people();
        ui.selected_person_id = Some(anchor.id.clone());
        ui.refresh_selected_person();
        let ctx = egui::Context::default();
        apply_desktop_style(&ctx);
        let size = egui::vec2(1440., 960.);
        click(&ctx, &mut ui, size, "profile:add-relative");
        assert!(ui.show_add_person);
        assert_eq!(ui.person_form.relative_to.as_ref(), Some(&anchor.id));
        click(&ctx, &mut ui, size, "person:save");
        assert!(ui.show_add_person);
        ui.person_form.relative_kind = Some(RelativeKind::Child);
        ui.person_form.given = "New child".into();
        ui.person_form.relationship_notes = "Documentary claim".into();
        ui.selected_person_id = Some(other.id.clone());
        ui.refresh_selected_person();
        click(&ctx, &mut ui, size, "person:save");
        assert!(!ui.show_add_person, "{}", ui.status_msg);
        let app = ui.app.as_ref().unwrap();
        assert_eq!(app.list_people().unwrap().len(), 3);
        let links = app.database().list_all_relationships().unwrap();
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].person1_id, anchor.id);
        assert_eq!(links[0].rel_type, RelationshipType::ParentChild);
        assert_eq!(links[0].notes.as_deref(), Some("Documentary claim"));
        assert_eq!(
            app.get_person(&links[0].person2_id).unwrap().display_name(),
            "New child"
        );
        assert_eq!(ui.selected_person_id.as_ref(), Some(&anchor.id));
        ui.current_tab = Tab::FamilyTree;
        click(&ctx, &mut ui, size, "tree:add-relative");
        assert_eq!(ui.current_tab, Tab::People);
        assert_eq!(ui.person_form.relative_to.as_ref(), Some(&anchor.id));
        click(&ctx, &mut ui, size, "person:cancel");
        assert!(!ui.show_add_person);
        assert_eq!(ui.app.as_ref().unwrap().list_people().unwrap().len(), 3);
    }

    #[test]
    fn desktop_problem_review_exact_record_navigation_and_stale_findings() {
        let library = Application::open_in_memory().unwrap();
        let a = library
            .add_person(Some("Same"), Some("Name"), Sex::Unknown, None)
            .unwrap();
        let b = library
            .add_person(Some("Same"), Some("Name"), Sex::Unknown, None)
            .unwrap();
        let mut ui = KinforgeApp::new();
        ui.app = Some(library);
        ui.refresh_people();
        ui.selected_person_id = Some(a.id.clone());
        ui.refresh_selected_person();
        ui.current_tab = Tab::Research;
        let ctx = egui::Context::default();
        apply_desktop_style(&ctx);
        let size = egui::vec2(1440., 960.);
        click(&ctx, &mut ui, size, "research:problems");
        click(&ctx, &mut ui, size, "problems:refresh");
        let index = if a.id.as_str() < b.id.as_str() { 1 } else { 0 };
        click(
            &ctx,
            &mut ui,
            size,
            &format!("problems:{index}:person:{}", b.id),
        );
        assert_eq!(ui.current_tab, Tab::People);
        assert_eq!(ui.selected_person_id.as_ref(), Some(&b.id));
        ui.edit_person = Some((b.clone(), b.clone()));
        ui.navigate_problem(problem_workspace::Action::Person(a.id.clone()));
        assert!(ui.edit_person.is_some());
        assert!(ui.problems.error.is_some());
        assert_eq!(ui.selected_person_id.as_ref(), Some(&b.id));
        ui.edit_person = None;
        ui.app.as_ref().unwrap().delete_person(&a.id).unwrap();
        ui.navigate_problem(problem_workspace::Action::Person(a.id));
        assert!(ui.problems.error.as_ref().unwrap().contains("Refresh"));
        assert_eq!(ui.selected_person_id.as_ref(), Some(&b.id));
    }

    #[test]
    fn problem_review_opens_current_event_and_relationship_and_preserves_drafts() {
        let library = Application::open_in_memory().unwrap();
        let a = library
            .add_person(Some("Same"), Some("Name"), Sex::Unknown, None)
            .unwrap();
        let b = library
            .add_person(Some("Same"), Some("Name"), Sex::Unknown, None)
            .unwrap();
        let event = Event::new(EventType::Birth, b.id.clone());
        library.database().insert_event(&event).unwrap();
        let rel = library
            .add_relationship(
                RelationshipType::Spouse,
                a.id.clone(),
                b.id.clone(),
                Some("Original evidence"),
            )
            .unwrap();
        let duplicate = library
            .add_relationship(
                RelationshipType::Spouse,
                b.id.clone(),
                a.id.clone(),
                Some("Separate evidence"),
            )
            .unwrap();
        let mut ui = KinforgeApp::new();
        ui.app = Some(library);
        ui.refresh_people();
        ui.current_tab = Tab::Research;
        ui.selected_person_id = Some(a.id.clone());
        ui.refresh_selected_person();
        let ctx = egui::Context::default();
        apply_desktop_style(&ctx);
        let size = egui::vec2(1440., 960.);
        click(&ctx, &mut ui, size, "research:problems");
        click(&ctx, &mut ui, size, "problems:refresh");
        click(
            &ctx,
            &mut ui,
            size,
            &format!("problems:0:relationship:{}", duplicate.id),
        );
        assert_eq!(ui.selected_person_id.as_ref(), Some(&b.id));
        assert_eq!(ui.edit_relationship.as_ref().unwrap().0, duplicate);
        ui.edit_relationship.as_mut().unwrap().1.notes = Some("Unsaved draft".into());
        ui.navigate_problem(problem_workspace::Action::Event(event.id.clone()));
        assert!(ui.edit_event.is_none());
        assert_eq!(
            ui.edit_relationship.as_ref().unwrap().1.notes.as_deref(),
            Some("Unsaved draft")
        );
        ui.edit_relationship = None;
        ui.navigate_problem(problem_workspace::Action::Event(event.id.clone()));
        assert_eq!(ui.edit_event.as_ref().unwrap().original, event);
        assert_eq!(ui.selected_person_id.as_ref(), Some(&b.id));
        ui.edit_event = None;
        assert_eq!(
            ui.app.as_ref().unwrap().get_relationship(&rel.id).unwrap(),
            rel
        );
        assert_eq!(
            ui.app
                .as_ref()
                .unwrap()
                .get_relationship(&duplicate.id)
                .unwrap(),
            duplicate
        );
        assert_eq!(
            ui.app.as_ref().unwrap().get_event(&event.id).unwrap(),
            event
        );
    }

    #[test]
    fn bookmarks_toggle_exact_selected_person_and_empty_filter() {
        let library = Application::open_in_memory().unwrap();
        let a = library
            .add_person(Some("Same"), Some("Name"), Sex::Unknown, None)
            .unwrap();
        let b = library
            .add_person(Some("Same"), Some("Name"), Sex::Unknown, None)
            .unwrap();
        let mut ui = KinforgeApp::new();
        ui.app = Some(library);
        ui.refresh_people();
        ui.selected_person_id = Some(a.id.clone());
        ui.refresh_selected_person();
        let ctx = egui::Context::default();
        apply_desktop_style(&ctx);
        let size = egui::vec2(1440., 960.);
        click(&ctx, &mut ui, size, "bookmarks:filter");
        assert!(ui.person_groups.members().unwrap().is_empty());
        assert!(ui
            .app
            .as_ref()
            .unwrap()
            .list_person_groups()
            .unwrap()
            .is_empty());
        click(&ctx, &mut ui, size, "bookmarks:toggle");
        assert!(ui.person_groups.bookmarked(&a.id));
        assert!(!ui.person_groups.bookmarked(&b.id));
        assert!(ui.person_groups.members().unwrap().contains(&a.id));
        assert_eq!(ui.person_groups.members().unwrap().len(), 1);
        click(&ctx, &mut ui, size, "bookmarks:toggle");
        assert!(ui.person_groups.members().unwrap().is_empty());
        click(&ctx, &mut ui, size, "bookmarks:filter");
        assert!(ui.person_groups.members().is_none());
        assert_eq!(ui.app.as_ref().unwrap().list_people().unwrap().len(), 2);
    }

    #[test]
    fn people_navigation_respects_collection_filter_and_clear_all() {
        let library = Application::open_in_memory().unwrap();
        let a = library
            .add_person(Some("Able"), Some("Name"), Sex::Female, None)
            .unwrap();
        let b = library
            .add_person(Some("Baker"), Some("Name"), Sex::Female, None)
            .unwrap();
        let c = library
            .add_person(Some("Charlie"), Some("Name"), Sex::Female, None)
            .unwrap();
        library.set_person_bookmark(&a.id, true).unwrap();
        library.set_person_bookmark(&c.id, true).unwrap();
        let mut ui = KinforgeApp::new();
        ui.app = Some(library);
        ui.refresh_people();
        ui.selected_person_id = Some(a.id.clone());
        ui.refresh_selected_person();
        ui.people_directory.order = people_directory::Order::GivenAscending;
        let ctx = egui::Context::default();
        apply_desktop_style(&ctx);
        let size = egui::vec2(1440., 960.);
        click(&ctx, &mut ui, size, "bookmarks:filter");
        click(&ctx, &mut ui, size, "people:next");
        assert_eq!(ui.selected_person_id.as_ref(), Some(&c.id));
        click(&ctx, &mut ui, size, "people:next");
        assert_eq!(ui.selected_person_id.as_ref(), Some(&c.id));
        click(&ctx, &mut ui, size, "people:previous");
        assert_eq!(ui.selected_person_id.as_ref(), Some(&a.id));
        click(&ctx, &mut ui, size, "people:clear-all-filters");
        assert!(ui.person_groups.members().is_none());
        assert_eq!(
            ui.people_directory.order,
            people_directory::Order::GivenAscending
        );
        click(&ctx, &mut ui, size, "people:next");
        assert_eq!(ui.selected_person_id.as_ref(), Some(&b.id));
        assert!(ui.person_groups.bookmarked(&a.id));
        assert!(ui.person_groups.bookmarked(&c.id));
        assert!(!ui.person_groups.bookmarked(&b.id));
    }

    #[test]
    fn place_directory_similar_name_review_retains_original_localities() {
        let app = Application::open_in_memory().unwrap();
        let db = app.database();
        let a = Place::new("St. Mary");
        let b = Place::new("ST MARY");
        let c = Place::new("St. Mary Parish");
        for place in [&a, &b, &c] {
            db.insert_place(place).unwrap();
        }
        let token = db.change_token().unwrap();
        let mut ui = KinforgeApp::new();
        ui.app = Some(app);
        ui.current_tab = Tab::Places;
        let ctx = egui::Context::default();
        apply_desktop_style(&ctx);
        let size = egui::vec2(1440., 960.);
        click(&ctx, &mut ui, size, &format!("place:inspect:{}", a.id));
        click(&ctx, &mut ui, size, "place-usage:similar");
        frame(&ctx, &mut ui, size, vec![]);
        assert!(ui.place_usage.is_none());
        assert!(ui.place_name_only);
        assert_eq!(ui.place_directory.filtered.len(), 2);
        click(&ctx, &mut ui, size, &format!("place:inspect:{}", b.id));
        assert_eq!(ui.place_usage.as_ref().unwrap().place, b);
        let db = ui.app.as_ref().unwrap().database();
        assert_eq!(db.change_token().unwrap(), token);
        assert_eq!(db.get_place(&a.id).unwrap(), a);
        assert_eq!(db.get_place(&c.id).unwrap(), c);
    }

    #[test]
    fn map_assertion_preview_closes_panel_and_clears_without_mutating_locality() {
        let app = Application::open_in_memory().unwrap();
        let place = app
            .add_place("Synthetic locality", Some(47.), Some(6.), None)
            .unwrap();
        let record = LocalityAssertion {
            id: LocalityAssertionId::new(),
            place_id: place.id.clone(),
            value: LocalityValue::Coordinates {
                latitude: 48.,
                longitude: 7.,
                uncertainty_metres: Some(100.),
            },
            from: None,
            to: None,
            provenance: "Synthetic map".into(),
            notes: None,
        };
        app.add_locality_assertion(&place, &record).unwrap();
        let token = app.database().change_token().unwrap();
        let mut ui = KinforgeApp::new();
        ui.app = Some(app);
        ui.current_tab = Tab::Geography;
        ui.geography.focus_location(&place);
        ui.geography.open_map();
        let ctx = egui::Context::default();
        apply_desktop_style(&ctx);
        let size = egui::vec2(1440., 960.);
        click(&ctx, &mut ui, size, "geo:locations");
        click(&ctx, &mut ui, size, "geo:assertions");
        click(&ctx, &mut ui, size, &format!("geo:preview:{}", record.id));
        assert_eq!(ui.geography.previewed_assertion(), Some(&record));
        assert_eq!(ui.geography.panel_visibility(), (false, false));
        click(&ctx, &mut ui, size, "geo:clear-preview");
        assert!(ui.geography.previewed_assertion().is_none());
        let db = ui.app.as_ref().unwrap().database();
        assert_eq!(db.get_place(&place.id).unwrap(), place);
        assert_eq!(
            db.list_locality_assertions_for_place(&place.id).unwrap(),
            vec![record]
        );
        assert_eq!(db.change_token().unwrap(), token);
    }

    #[test]
    fn locality_assertion_editor_cancel_save_and_alias_navigation() {
        let app = Application::open_in_memory().unwrap();
        let place = app
            .add_place("Recorded locality", None, None, None)
            .unwrap();
        let other = app
            .add_place("Recorded locality", None, None, None)
            .unwrap();
        let mut ui = KinforgeApp::new();
        ui.app = Some(app);
        ui.current_tab = Tab::Places;
        let ctx = egui::Context::default();
        apply_desktop_style(&ctx);
        let size = egui::vec2(1440., 960.);
        click(&ctx, &mut ui, size, &format!("place:inspect:{}", place.id));
        click(&ctx, &mut ui, size, "locality:section");
        click(&ctx, &mut ui, size, "locality:add");
        assert!(ui.has_open_editor());
        click(&ctx, &mut ui, size, "locality:cancel");
        assert!(!ui.locality_editor.has_draft());
        assert!(ui
            .app
            .as_ref()
            .unwrap()
            .database()
            .list_locality_assertions()
            .unwrap()
            .is_empty());
        click(&ctx, &mut ui, size, "locality:add");
        click(&ctx, &mut ui, size, "locality:save");
        assert!(ui.locality_editor.has_draft());
        for (field, value) in [
            ("locality:name", "Alte Stadt"),
            ("locality:language", "de"),
            ("locality:from", "1800-01-01"),
            ("locality:source", "Synthetic register"),
        ] {
            click(&ctx, &mut ui, size, field);
            frame(&ctx, &mut ui, size, vec![egui::Event::Text(value.into())]);
        }
        click(&ctx, &mut ui, size, "locality:save");
        assert!(!ui.locality_editor.has_draft());
        let db = ui.app.as_ref().unwrap().database();
        let saved = db.list_locality_assertions_for_place(&place.id).unwrap();
        assert_eq!(saved.len(), 1);
        assert_eq!(
            saved[0].value,
            LocalityValue::Name {
                text: "Alte Stadt".into(),
                language: Some("de".into())
            }
        );
        assert_eq!(saved[0].provenance, "Synthetic register");
        assert!(db
            .list_locality_assertions_for_place(&other.id)
            .unwrap()
            .is_empty());
        assert_eq!(db.get_place(&place.id).unwrap(), place);
        click(&ctx, &mut ui, size, "place-usage:back");
        click(&ctx, &mut ui, size, "place:search");
        frame(
            &ctx,
            &mut ui,
            size,
            vec![egui::Event::Text("alias: alte stadt @ 1837-12-10".into())],
        );
        frame(&ctx, &mut ui, size, vec![]);
        assert_eq!(ui.place_directory.filtered.len(), 1);
        click(&ctx, &mut ui, size, &format!("place:inspect:{}", place.id));
        assert_eq!(ui.place_usage.as_ref().unwrap().place, place);
    }

    #[test]
    fn jurisdiction_search_navigates_to_the_exact_evidence_bearing_place() {
        let app = Application::open_in_memory().unwrap();
        let db = app.database();
        let place = Place::new("Same locality name");
        let other = Place::new("Same locality name");
        db.insert_place(&place).unwrap();
        db.insert_place(&other).unwrap();
        let evidence = JurisdictionRecord {
            id: JurisdictionId::new(),
            place_id: place.id.clone(),
            from: kinforge_core::calendar::CivilDate::parse_iso("1800-01-01").unwrap(),
            to: kinforge_core::calendar::CivilDate::parse_iso("1850-12-31").unwrap(),
            category: "Civil".into(),
            name: "Historic district".into(),
            provenance: "Synthetic register".into(),
        };
        app.add_jurisdiction_evidence(&evidence).unwrap();
        let token = db.change_token().unwrap();
        let mut ui = KinforgeApp::new();
        ui.app = Some(app);
        ui.current_tab = Tab::Places;
        let ctx = egui::Context::default();
        apply_desktop_style(&ctx);
        let size = egui::vec2(900., 600.);
        click(&ctx, &mut ui, size, "place:search");
        frame(
            &ctx,
            &mut ui,
            size,
            vec![egui::Event::Text("jurisdiction: historic".into())],
        );
        frame(&ctx, &mut ui, size, vec![]);
        assert_eq!(ui.place_directory.filtered.len(), 1);
        click(&ctx, &mut ui, size, &format!("place:inspect:{}", place.id));
        assert_eq!(ui.place_usage.as_ref().unwrap().place, place);
        let db = ui.app.as_ref().unwrap().database();
        assert_eq!(
            db.list_jurisdictions_for_place(&place.id).unwrap(),
            vec![evidence]
        );
        assert_eq!(db.get_place(&other.id).unwrap(), other);
        assert_eq!(db.change_token().unwrap(), token);
    }

    #[test]
    fn place_inspector_adds_jurisdiction_and_protects_draft_navigation() {
        let app = Application::open_in_memory().unwrap();
        let db = app.database();
        let parent = Place::new("Synthetic region");
        let mut place = Place::new("Synthetic locality");
        place.parent_id = Some(parent.id.clone());
        db.insert_place(&parent).unwrap();
        db.insert_place(&place).unwrap();
        let existing = JurisdictionRecord {
            id: JurisdictionId::new(),
            place_id: place.id.clone(),
            from: kinforge_core::calendar::CivilDate::parse_iso("1800-01-01").unwrap(),
            to: kinforge_core::calendar::CivilDate::parse_iso("1900-01-01").unwrap(),
            category: "Civil".into(),
            name: "District".into(),
            provenance: "Register A".into(),
        };
        app.add_jurisdiction_evidence(&existing).unwrap();
        let mut ui = KinforgeApp::new();
        ui.app = Some(app);
        ui.refresh_people();
        ui.current_tab = Tab::Places;
        let ctx = egui::Context::default();
        apply_desktop_style(&ctx);
        let size = egui::vec2(1440., 960.);
        click(&ctx, &mut ui, size, &format!("place:inspect:{}", place.id));
        click(
            &ctx,
            &mut ui,
            size,
            &format!("jurisdiction:alternative:{}", existing.id),
        );
        assert!(ui.place_jurisdiction_editor.has_draft());
        click(&ctx, &mut ui, size, "place-usage:back");
        assert_eq!(ui.place_usage.as_ref().unwrap().place.id, place.id);
        click(&ctx, &mut ui, size, "place-usage:parent");
        assert_eq!(ui.place_usage.as_ref().unwrap().place.id, place.id);
        click(&ctx, &mut ui, size, "jurisdiction:save");
        assert!(ui.place_jurisdiction_editor.has_draft());
        assert_eq!(
            ui.app
                .as_ref()
                .unwrap()
                .database()
                .list_jurisdictions()
                .unwrap(),
            vec![existing.clone()]
        );
        click(&ctx, &mut ui, size, "jurisdiction:provenance");
        frame(
            &ctx,
            &mut ui,
            size,
            vec![egui::Event::Text("Register B".into())],
        );
        click(&ctx, &mut ui, size, "jurisdiction:save");
        assert!(!ui.place_jurisdiction_editor.has_draft());
        let records = &ui.place_usage.as_ref().unwrap().jurisdictions;
        assert_eq!(records.len(), 2);
        assert!(records.contains(&existing));
        assert!(records.iter().any(|r| r.provenance == "Register B"));
    }

    #[test]
    fn place_consolidation_requires_explicit_review_and_preserves_event() {
        let app = Application::open_in_memory().unwrap();
        let db = app.database();
        let source = Place::new("Synthetic duplicate");
        let mut target = source.clone();
        target.id = PlaceId::new();
        db.insert_place(&source).unwrap();
        db.insert_place(&target).unwrap();
        let person = Person::new(Sex::Unknown);
        db.insert_person(&person).unwrap();
        let mut event = Event::new(EventType::Birth, person.id.clone());
        event.place_id = Some(source.id.clone());
        db.insert_event(&event).unwrap();
        let mut ui = KinforgeApp::new();
        ui.app = Some(app);
        ui.refresh_people();
        ui.current_tab = Tab::Places;
        let ctx = egui::Context::default();
        apply_desktop_style(&ctx);
        let size = egui::vec2(1440., 960.);
        click(&ctx, &mut ui, size, &format!("place:inspect:{}", source.id));
        for commit in [false, true] {
            click(
                &ctx,
                &mut ui,
                size,
                &format!("place-usage:merge:{}", target.id),
            );
            assert!(ui.place_merge_review.is_some());
            click(&ctx, &mut ui, size, "place-merge:commit");
            assert!(ui.place_merge_review.is_some());
            assert!(ui.app.as_ref().unwrap().get_place(&source.id).is_ok());
            if commit {
                click(&ctx, &mut ui, size, "place-merge:ack");
                click(&ctx, &mut ui, size, "place-merge:commit");
            } else {
                click(&ctx, &mut ui, size, "place-merge:cancel");
            }
            assert!(ui.place_merge_review.is_none());
        }
        assert_eq!(ui.place_usage.as_ref().unwrap().place, target);
        let db = ui.app.as_ref().unwrap().database();
        assert!(db.get_place(&source.id).is_err());
        event.place_id = Some(target.id.clone());
        assert_eq!(db.get_event(&event.id).unwrap(), event);
    }

    #[test]
    fn place_inspection_navigates_hierarchy_and_opens_exact_event() {
        let app = Application::open_in_memory().unwrap();
        let db = app.database();
        let region = Place::new("Synthetic region");
        let mut town = Place::new("Synthetic town");
        town.parent_id = Some(region.id.clone());
        let duplicate = Place::new("Synthetic town");
        for place in [&region, &town, &duplicate] {
            db.insert_place(place).unwrap();
        }
        let person = app
            .add_person(Some("Synthetic"), Some("Researcher"), Sex::Unknown, None)
            .unwrap();
        let mut event = Event::new(EventType::Birth, person.id.clone());
        event.place_id = Some(town.id.clone());
        db.insert_event(&event).unwrap();
        let mut ui = KinforgeApp::new();
        ui.app = Some(app);
        ui.refresh_people();
        ui.current_tab = Tab::Places;
        let ctx = egui::Context::default();
        apply_desktop_style(&ctx);
        let size = egui::vec2(1440., 960.);
        click(&ctx, &mut ui, size, &format!("place:inspect:{}", region.id));
        assert_eq!(ui.place_usage.as_ref().unwrap().place.id, region.id);
        assert!(ui.place_usage.as_ref().unwrap().events.is_empty());
        click(
            &ctx,
            &mut ui,
            size,
            &format!("place-usage:child:{}", town.id),
        );
        assert_eq!(ui.place_usage.as_ref().unwrap().events, vec![event.clone()]);
        click(&ctx, &mut ui, size, "place-usage:parent");
        assert_eq!(ui.place_usage.as_ref().unwrap().place.id, region.id);
        click(
            &ctx,
            &mut ui,
            size,
            &format!("place-usage:child:{}", town.id),
        );
        event.notes = Some("New source evidence".into());
        ui.app
            .as_ref()
            .unwrap()
            .database()
            .update_event(&event)
            .unwrap();
        click(
            &ctx,
            &mut ui,
            size,
            &format!("place-usage:event:{}", event.id),
        );
        assert!(ui.edit_event.is_none());
        click(&ctx, &mut ui, size, "place-usage:refresh");
        click(
            &ctx,
            &mut ui,
            size,
            &format!("place-usage:event:{}", event.id),
        );
        assert_eq!(ui.current_tab, Tab::People);
        assert_eq!(ui.selected_person_id.as_ref(), Some(&person.id));
        assert_eq!(ui.edit_event.as_ref().unwrap().original, event);
        ui.edit_event.as_mut().unwrap().draft.notes = Some("Reviewed source evidence".into());
        click(&ctx, &mut ui, size, "Save changes");
        assert!(ui.edit_event.is_none(), "{}", ui.status_msg);
        let saved = ui
            .app
            .as_ref()
            .unwrap()
            .database()
            .get_event(&event.id)
            .unwrap();
        assert_eq!(saved.notes.as_deref(), Some("Reviewed source evidence"));
        assert_eq!(saved.place_id.as_ref(), Some(&town.id));
        ui.current_tab = Tab::Places;
        click(&ctx, &mut ui, size, "place-usage:back");
        click(
            &ctx,
            &mut ui,
            size,
            &format!("place:inspect:{}", duplicate.id),
        );
        assert!(ui.place_usage.as_ref().unwrap().events.is_empty());
    }

    #[test]
    fn selected_transfer_full_window_pointer_review_cancel_and_commit() {
        let dir = std::env::temp_dir().join(format!("kf-transfer-window-{}", PersonId::new()));
        std::fs::create_dir(&dir).unwrap();
        struct Cleanup(PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let _cleanup = Cleanup(dir.clone());
        let source = Application::open(Config {
            database_path: dir.join("source.db"),
            backup_on_open: false,
            automatic_backup_minutes: 0,
            ..Config::default()
        })
        .unwrap();
        let destination_path = dir.join("destination.db");
        let destination = Application::open(Config {
            database_path: destination_path.clone(),
            backup_on_open: false,
            automatic_backup_minutes: 0,
            ..Config::default()
        })
        .unwrap();
        let a = source
            .add_person(Some("Same"), Some("Name"), Sex::Female, None)
            .unwrap();
        let b = source
            .add_person(Some("Same"), Some("Name"), Sex::Female, None)
            .unwrap();
        let c = source
            .add_person(Some("Excluded"), None, Sex::Unknown, None)
            .unwrap();
        let mut ui = KinforgeApp::new();
        ui.app = Some(source);
        ui.refresh_people();
        ui.selected_person_id = Some(a.id.clone());
        ui.refresh_selected_person();
        let ctx = egui::Context::default();
        apply_desktop_style(&ctx);
        let size = egui::vec2(1440., 960.);
        ui.recent_libraries = vec![dir.join("source.db"), destination_path.clone()];
        for mode in 0..3 {
            let commit = mode == 2;
            click(&ctx, &mut ui, size, "people:copy-selected");
            assert!(
                ui.selected_transfer.is_some(),
                "transfer mode {mode}: {}",
                ui.status_msg
            );
            click(&ctx, &mut ui, size, &format!("transfer:person:{}", b.id));
            click(&ctx, &mut ui, size, "transfer:selected-only");
            frame(&ctx, &mut ui, size, vec![]);
            ACTION_RECTS.with(|r| {
                let rects = r.borrow();
                assert!(rects.contains_key(&format!("transfer:person:{}", a.id)));
                assert!(rects.contains_key(&format!("transfer:person:{}", b.id)));
                assert!(!rects.contains_key(&format!("transfer:person:{}", c.id)));
            });
            click(&ctx, &mut ui, size, "transfer:selected-only");
            if mode == 1 {
                click(&ctx, &mut ui, size, "transfer:recent");
                click(&ctx, &mut ui, size, "transfer:recent:1");
                assert!(destination.list_people().unwrap().is_empty());
            } else if commit {
                let _ = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                        dropped_files: vec![egui::DroppedFile {
                            path: Some(destination_path.clone()),
                            ..Default::default()
                        }],
                        ..Default::default()
                    },
                    |root| ui.render(root),
                );
                assert!(destination.list_people().unwrap().is_empty());
            } else {
                click(&ctx, &mut ui, size, "transfer:destination");
                frame(
                    &ctx,
                    &mut ui,
                    size,
                    vec![egui::Event::Text(destination_path.display().to_string())],
                );
            }
            click(&ctx, &mut ui, size, "transfer:review");
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            while ui.selected_transfer.as_ref().unwrap().busy() {
                assert!(std::time::Instant::now() < deadline);
                frame(&ctx, &mut ui, size, vec![]);
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            click(&ctx, &mut ui, size, "transfer:confirm");
            assert!(destination.list_people().unwrap().is_empty());
            assert!(!ui.selected_transfer.as_ref().unwrap().busy());
            if !commit {
                click(&ctx, &mut ui, size, "transfer:cancel");
                assert!(ui.selected_transfer.is_none());
                continue;
            }
            click(&ctx, &mut ui, size, "transfer:acknowledge");
            click(&ctx, &mut ui, size, "transfer:confirm");
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            while ui.selected_transfer.as_ref().unwrap().busy() {
                assert!(std::time::Instant::now() < deadline);
                frame(&ctx, &mut ui, size, vec![]);
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            click(&ctx, &mut ui, size, "transfer:done");
            assert!(ui.selected_transfer.is_none());
        }
        assert_eq!(destination.list_people().unwrap().len(), 2);
        assert_eq!(destination.get_person(&a.id).unwrap(), a);
        assert_eq!(destination.get_person(&b.id).unwrap(), b);
        assert!(destination.get_person(&c.id).is_err());
        assert_eq!(destination.recovery_details().unwrap().points.len(), 1);
        assert_eq!(ui.app.as_ref().unwrap().list_people().unwrap().len(), 3);
        assert_eq!(ui.selected_person_id.as_ref(), Some(&a.id));
    }

    #[test]
    fn reveal_selected_person_clears_directory_and_group_filters() {
        let library = Application::open_in_memory().unwrap();
        let a = library
            .add_person(Some("Same"), Some("Name"), Sex::Female, None)
            .unwrap();
        let b = library
            .add_person(Some("Same"), Some("Name"), Sex::Female, None)
            .unwrap();
        let mut ui = KinforgeApp::new();
        ui.app = Some(library);
        ui.refresh_people();
        ui.selected_person_id = Some(b.id.clone());
        ui.refresh_selected_person();
        let ctx = egui::Context::default();
        apply_desktop_style(&ctx);
        let size = egui::vec2(1440., 960.);
        click(&ctx, &mut ui, size, "bookmarks:filter");
        ui.people_directory.sex = people_directory::SexFilter::Male;
        ui.people_directory.name = people_directory::NameFilter::Unnamed;
        ui.people_directory.order = people_directory::Order::SurnameDescending;
        ui.people_search = "not this person".into();
        click(&ctx, &mut ui, size, "people:reveal-selected");
        assert!(ui.person_groups.members().is_none());
        assert_eq!(ui.selected_person_id.as_ref(), Some(&b.id));
        assert_eq!(
            ui.people_directory.order,
            people_directory::Order::SurnameDescending
        );
        let rows = ui.people_directory.indices(&ui.people, &ui.people_search);
        assert_eq!(rows.len(), 1);
        assert_eq!(ui.people[rows[0]].id, b.id);
        assert_ne!(ui.people[rows[0]].id, a.id);
        assert_eq!(ui.app.as_ref().unwrap().list_people().unwrap().len(), 2);
    }

    #[test]
    fn person_groups_create_and_filter_exact_same_name_identity() {
        let library = Application::open_in_memory().unwrap();
        let a = library
            .add_person(Some("Same"), Some("Name"), Sex::Unknown, None)
            .unwrap();
        let b = library
            .add_person(Some("Same"), Some("Name"), Sex::Unknown, None)
            .unwrap();
        let mut ui = KinforgeApp::new();
        ui.app = Some(library);
        ui.refresh_people();
        ui.selected_person_id = Some(a.id.clone());
        ui.refresh_selected_person();
        let ctx = egui::Context::default();
        apply_desktop_style(&ctx);
        let size = egui::vec2(1440., 960.);
        click(&ctx, &mut ui, size, "groups:manage");
        ui.person_groups.new_name = "Bookmarks".into();
        click(&ctx, &mut ui, size, "groups:create");
        assert!(ui.person_groups.members().unwrap().is_empty());
        click(&ctx, &mut ui, size, "groups:membership");
        assert!(ui.person_groups.members().unwrap().contains(&a.id));
        assert!(!ui.person_groups.members().unwrap().contains(&b.id));
        let groups = ui.app.as_ref().unwrap().list_person_groups().unwrap();
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].members, vec![a.id.clone()]);
        click(&ctx, &mut ui, size, "groups:membership");
        assert!(ui.person_groups.members().unwrap().is_empty());
        assert_eq!(ui.app.as_ref().unwrap().list_people().unwrap().len(), 2);
    }

    #[test]
    fn contextual_link_existing_from_tree_preserves_anchor_and_requires_role() {
        let library = Application::open_in_memory().unwrap();
        let a = library
            .add_person(Some("Same"), Some("Name"), Sex::Unknown, None)
            .unwrap();
        let b = library
            .add_person(Some("Same"), Some("Name"), Sex::Unknown, None)
            .unwrap();
        let c = library
            .add_person(Some("Same"), Some("Name"), Sex::Unknown, None)
            .unwrap();
        let mut ui = KinforgeApp::new();
        ui.app = Some(library);
        ui.refresh_people();
        ui.selected_person_id = Some(a.id.clone());
        ui.refresh_selected_person();
        let ctx = egui::Context::default();
        apply_desktop_style(&ctx);
        let size = egui::vec2(1440., 960.);
        ui.current_tab = Tab::FamilyTree;
        click(&ctx, &mut ui, size, "tree:link-relative");
        assert_eq!(ui.current_tab, Tab::People);
        assert_eq!(ui.relationship_owner.as_ref(), Some(&a.id));
        ui.rel_person2_id_str = b.id.as_str();
        click(&ctx, &mut ui, size, "save-new-relationship");
        assert!(ui.show_add_relationship);
        assert!(ui
            .app
            .as_ref()
            .unwrap()
            .database()
            .list_all_relationships()
            .unwrap()
            .is_empty());
        click(&ctx, &mut ui, size, "relationship-role-picker");
        click(&ctx, &mut ui, size, "relationship-role:Adoptive parent");
        assert_eq!(
            ui.selected_relative_kind(),
            Some(RelativeKind::AdoptiveParent)
        );
        ui.rel_notes = "Reviewed source".into();
        ui.selected_person_id = Some(c.id.clone());
        ui.refresh_selected_person();
        click(&ctx, &mut ui, size, "save-new-relationship");
        assert!(!ui.show_add_relationship, "{}", ui.status_msg);
        let links = ui
            .app
            .as_ref()
            .unwrap()
            .database()
            .list_all_relationships()
            .unwrap();
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].person1_id, b.id);
        assert_eq!(links[0].person2_id, a.id);
        assert_eq!(links[0].rel_type, RelationshipType::AdoptiveParent);
        assert_eq!(links[0].notes.as_deref(), Some("Reviewed source"));
        assert_eq!(ui.selected_person_id.as_ref(), Some(&a.id));
        click(&ctx, &mut ui, size, "profile:jump:overview");
        click(&ctx, &mut ui, size, "profile:link-relative");
        assert!(
            ui.show_add_relationship,
            "Profile link action did not reopen the form"
        );
        click(&ctx, &mut ui, size, "cancel-new-relationship");
        assert!(!ui.show_add_relationship);
        assert_eq!(ui.app.as_ref().unwrap().list_people().unwrap().len(), 3);
    }

    #[test]
    fn people_directory_filter_keeps_exact_selected_person_and_refreshes() {
        let library = Application::open_in_memory().unwrap();
        let a = library
            .add_person(Some("Alex"), Some("Example"), Sex::Female, None)
            .unwrap();
        let b = library
            .add_person(Some("Alex"), Some("Example"), Sex::Male, None)
            .unwrap();
        let c = library.add_person(None, None, Sex::Unknown, None).unwrap();
        let mut ui = KinforgeApp::new();
        ui.app = Some(library);
        ui.refresh_people();
        ui.selected_person_id = Some(a.id.clone());
        ui.refresh_selected_person();
        let ctx = egui::Context::default();
        apply_desktop_style(&ctx);
        let size = egui::vec2(1440., 960.);
        ui.people_directory.sex = people_directory::SexFilter::Male;
        ui.people_directory.order = people_directory::Order::SurnameDescending;
        ui.people_search = "example alex".into();
        frame(&ctx, &mut ui, size, vec![]);
        assert_eq!(ui.selected_person_id.as_ref(), Some(&a.id));
        ACTION_RECTS.with(|r| {
            let r = r.borrow();
            assert!(r.contains_key(&format!("person:{}", b.id)));
            assert!(!r.contains_key(&format!("person:{}", a.id)));
            assert!(!r.contains_key(&format!("person:{}", c.id)));
        });
        click(&ctx, &mut ui, size, &format!("person:{}", b.id));
        assert_eq!(ui.selected_person_id.as_ref(), Some(&b.id));
        ui.app.as_ref().unwrap().delete_person(&b.id).unwrap();
        ui.refresh_people();
        assert!(ui
            .people_directory
            .indices(&ui.people, &ui.people_search)
            .is_empty());
    }

    #[test]
    fn exact_person_history_back_forward_branch_and_deleted_record() {
        let app = Application::open_in_memory().unwrap();
        let a = app
            .add_person(Some("Same"), Some("Name"), Sex::Unknown, None)
            .unwrap();
        let b = app
            .add_person(Some("Same"), Some("Name"), Sex::Unknown, None)
            .unwrap();
        let c = app
            .add_person(Some("Other"), Some("Relative"), Sex::Unknown, None)
            .unwrap();
        let mut ui = KinforgeApp::new();
        ui.app = Some(app);
        ui.refresh_people();
        ui.selected_person_id = Some(a.id.clone());
        ui.refresh_selected_person();
        let ctx = egui::Context::default();
        apply_desktop_style(&ctx);
        let size = egui::vec2(1440., 960.);
        click(&ctx, &mut ui, size, &format!("person:{}", b.id));
        click(&ctx, &mut ui, size, &format!("person:{}", c.id));
        click(&ctx, &mut ui, size, "person-history:back");
        assert_eq!(ui.selected_person_id.as_ref(), Some(&b.id));
        click(&ctx, &mut ui, size, "person-history:back");
        assert_eq!(ui.selected_person_id.as_ref(), Some(&a.id));
        click(&ctx, &mut ui, size, "person-history:forward");
        assert_eq!(ui.selected_person_id.as_ref(), Some(&b.id));
        ui.edit_person = Some((b.clone(), b.clone()));
        click(&ctx, &mut ui, size, "person-history:forward");
        assert_eq!(ui.selected_person_id.as_ref(), Some(&b.id));
        assert!(ui.edit_person.is_some());
        ui.edit_person = None;
        click(&ctx, &mut ui, size, &format!("person:{}", a.id));
        frame(&ctx, &mut ui, size, vec![]);
        assert!(ui.person_forward.is_empty());
        ui.app.as_ref().unwrap().delete_person(&b.id).unwrap();
        ui.refresh_people();
        assert!(!ui.person_back.contains(&b.id));
        assert_eq!(ui.app.as_ref().unwrap().list_people().unwrap().len(), 2);
    }

    #[test]
    fn profile_relative_card_navigates_without_mutating_relationships() {
        let app = Application::open_in_memory().unwrap();
        let parent = app
            .add_person(Some("Parent"), None, Sex::Unknown, None)
            .unwrap();
        let child = app
            .add_person(Some("Child"), None, Sex::Unknown, None)
            .unwrap();
        let relationship = app
            .add_relationship(
                RelationshipType::ParentChild,
                parent.id.clone(),
                child.id.clone(),
                None,
            )
            .unwrap();
        let mut ui = KinforgeApp::new();
        ui.app = Some(app);
        ui.refresh_people();
        ui.selected_person_id = Some(child.id.clone());
        ui.refresh_selected_person();
        let ctx = egui::Context::default();
        apply_desktop_style(&ctx);
        let size = egui::vec2(1440., 960.);
        click(
            &ctx,
            &mut ui,
            size,
            &format!("profile:relative:{}", parent.id),
        );
        assert_eq!(ui.selected_person_id.as_ref(), Some(&parent.id));
        assert_eq!(ui.current_tab, Tab::People);
        assert_eq!(ui.person_relationships.len(), 1);
        assert_eq!(ui.person_relationships[0].id, relationship.id);
    }
    #[test]
    fn compact_wide_descendant_chart_keeps_focal_card_visible_after_scope_change() {
        let library = Application::open_in_memory().unwrap();
        let root = library
            .add_person(Some("Synthetic"), Some("Root"), Sex::Unknown, None)
            .unwrap();
        for i in 0..8 {
            let child = library
                .add_person(
                    Some(&format!("Child {i}")),
                    Some("Synthetic"),
                    Sex::Unknown,
                    None,
                )
                .unwrap();
            library
                .database()
                .insert_relationship(&Relationship::new(
                    RelationshipType::ParentChild,
                    root.id.clone(),
                    child.id,
                ))
                .unwrap();
        }
        let mut ui = KinforgeApp::new();
        ui.app = Some(library);
        ui.refresh_people();
        ui.selected_person_id = Some(root.id.clone());
        ui.refresh_selected_person();
        ui.current_tab = Tab::FamilyTree;
        ui.family_tree.open_chart();
        let ctx = egui::Context::default();
        apply_desktop_style(&ctx);
        let size = egui::vec2(900., 600.);
        for _ in 0..24 {
            frame(&ctx, &mut ui, size, vec![]);
        }
        ui.family_tree.direction = family_tree::Direction::Descendants;
        for _ in 0..60 {
            frame(&ctx, &mut ui, size, vec![]);
        }
        let key = format!("tree:{}", root.id);
        let rect = ACTION_RECTS
            .with(|r| r.borrow().get(&key).copied())
            .expect("focal card must be visible");
        assert!(egui::Rect::from_min_size(egui::Pos2::ZERO, size).contains(rect.center()));
        assert_eq!(ui.selected_person_id, Some(root.id));
    }

    #[test]
    fn tree_card_selection_opens_the_correct_person_profile_without_mutation() {
        let app = Application::open_in_memory().unwrap();
        let parent = app
            .add_person(Some("Ancestor"), Some("Müller"), Sex::Female, None)
            .unwrap();
        let child = app
            .add_person(Some("Descendant"), Some("Müller"), Sex::Male, None)
            .unwrap();
        app.database()
            .insert_relationship(&Relationship::new(
                RelationshipType::ParentChild,
                parent.id.clone(),
                child.id.clone(),
            ))
            .unwrap();
        let mut ui = KinforgeApp::new();
        ui.app = Some(app);
        ui.refresh_people();
        ui.selected_person_id = Some(child.id.clone());
        ui.refresh_selected_person();
        let ctx = egui::Context::default();
        let size = egui::vec2(1200.0, 800.0);
        click(&ctx, &mut ui, size, "tab:FamilyTree");
        assert_eq!(ui.current_tab, Tab::FamilyTree);
        click(&ctx, &mut ui, size, "tree:chart");
        click(&ctx, &mut ui, size, &format!("tree:{}", parent.id));
        assert_eq!(ui.selected_person_id, Some(parent.id.clone()));
        click(&ctx, &mut ui, size, "Open profile");
        assert_eq!(ui.current_tab, Tab::People);
        assert_eq!(ui.selected_person_id, Some(parent.id.clone()));
        click(&ctx, &mut ui, size, "person-history:back");
        assert_eq!(ui.selected_person_id.as_ref(), Some(&child.id));
        click(&ctx, &mut ui, size, "tab:FamilyTree");
        click(&ctx, &mut ui, size, "workspace:immersive");
        assert!(ui.immersive_workspace);
        click(&ctx, &mut ui, size, "person-history:forward");
        assert_eq!(ui.selected_person_id.as_ref(), Some(&parent.id));
        assert_eq!(ui.current_tab, Tab::FamilyTree);
        assert!(ui.immersive_workspace);
        click(&ctx, &mut ui, size, "person-history:back");
        assert_eq!(ui.selected_person_id.as_ref(), Some(&child.id));
        let db = ui.app.as_ref().unwrap().database();
        assert_eq!(db.list_people().unwrap().len(), 2);
        assert_eq!(db.list_all_relationships().unwrap().len(), 1);
    }

    #[test]
    fn full_window_person_event_edit_delete_and_recovery() {
        let dir = std::env::temp_dir().join(format!("kf-ui-full-window-{}", PersonId::new()));
        std::fs::create_dir(&dir).unwrap();
        struct Cleanup(PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let _cleanup = Cleanup(dir.clone());
        let cfg = Config {
            database_path: dir.join("synthetic.db"),
            backup_on_open: false,
            backup_on_close: false,
            automatic_backup_minutes: 0,
            secondary_backup_dir: Some(dir.join("secondary")),
            ..Default::default()
        };
        let mut ui = KinforgeApp::new();
        ui.app = Some(Application::open_desktop(cfg.clone()).unwrap());
        let ctx = egui::Context::default();
        let size = egui::vec2(1200., 800.);
        fn enter(
            ctx: &egui::Context,
            ui: &mut KinforgeApp,
            size: egui::Vec2,
            label: &str,
            value: &str,
        ) {
            click(ctx, ui, size, label);
            frame(ctx, ui, size, vec![egui::Event::Text(value.into())]);
        }
        click(&ctx, &mut ui, size, "➕  Add Person");
        assert!(ui.show_add_person);
        enter(&ctx, &mut ui, size, "person:given", "Synthetic");
        enter(&ctx, &mut ui, size, "person:surname", "Acceptance");
        enter(&ctx, &mut ui, size, "person:sex", "Unknown");
        enter(&ctx, &mut ui, size, "person:notes", "Original evidence");
        click(&ctx, &mut ui, size, "person:save");
        assert!(!ui.show_add_person, "{}", ui.status_msg);
        let people = ui.app.as_ref().unwrap().list_people().unwrap();
        assert_eq!(people.len(), 1);
        let person = people[0].clone();
        assert_eq!(person.display_name(), "Synthetic Acceptance");
        assert_eq!(person.notes.as_deref(), Some("Original evidence"));
        click(&ctx, &mut ui, size, &format!("person:{}", person.id));
        assert_eq!(ui.selected_person_id, Some(person.id.clone()));
        click(&ctx, &mut ui, size, "event:add");
        enter(&ctx, &mut ui, size, "event:type", "Birth");
        enter(&ctx, &mut ui, size, "event:date", "1837-12-10");
        enter(&ctx, &mut ui, size, "event:notes", "Synthetic register");
        click(&ctx, &mut ui, size, "event:save");
        assert!(!ui.show_add_event, "{}", ui.status_msg);
        let events = ui
            .app
            .as_ref()
            .unwrap()
            .list_events_for_person(&person.id)
            .unwrap();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].event_type, EventType::Birth);
        assert_eq!(
            events[0].date.as_ref().unwrap().date_str().as_deref(),
            Some("1837-12-10")
        );
        assert_eq!(events[0].notes.as_deref(), Some("Synthetic register"));
        click(&ctx, &mut ui, size, "Edit person");
        assert!(ui.edit_person.is_some());
        enter(&ctx, &mut ui, size, "Research notes", " appended");
        click(&ctx, &mut ui, size, "Save changes");
        assert!(ui.edit_person.is_none(), "{}", ui.status_msg);
        let edited = ui.app.as_ref().unwrap().get_person(&person.id).unwrap();
        assert!(edited.notes.as_deref().unwrap().contains("appended"));
        assert!(edited
            .notes
            .as_deref()
            .unwrap()
            .contains("Original evidence"));
        // Cancellation is nondestructive, then confirmation requires a verified snapshot.
        let prior_points = ui.app.as_ref().unwrap().recovery_details().unwrap().points;
        click(&ctx, &mut ui, size, "profile:jump:manage");
        click(&ctx, &mut ui, size, "person:delete");
        click(&ctx, &mut ui, size, "person:cancel-delete");
        assert!(ui.confirm_delete_person.is_none());
        assert_eq!(ui.app.as_ref().unwrap().list_people().unwrap().len(), 1);
        click(&ctx, &mut ui, size, "person:delete");
        click(&ctx, &mut ui, size, "Confirm deletion");
        assert!(
            ui.app.as_ref().unwrap().list_people().unwrap().is_empty(),
            "{}",
            ui.status_msg
        );
        let snapshots: Vec<_> = ui
            .app
            .as_ref()
            .unwrap()
            .recovery_details()
            .unwrap()
            .points
            .into_iter()
            .filter(|p| !prior_points.iter().any(|old| old.path == p.path))
            .collect();
        assert_eq!(snapshots.len(), 1);
        let restored = dir.join("restored.db");
        Application::restore_backup_to(&snapshots[0].path, &restored).unwrap();
        drop(ui);
        let reopened = Application::open_desktop(cfg.clone()).unwrap();
        assert!(reopened.list_people().unwrap().is_empty());
        drop(reopened);
        let restored_app = Application::open_desktop(Config {
            database_path: restored,
            ..cfg
        })
        .unwrap();
        assert_eq!(restored_app.get_person(&person.id).unwrap(), edited);
        assert_eq!(
            restored_app.list_events_for_person(&person.id).unwrap(),
            events
        );
    }

    #[test]
    fn structured_holding_source_editor_preserves_verbatim_text() {
        let app = Application::open_in_memory().unwrap();
        let mut record = RepositoryRecord::new("Synthetic archive");
        record.provenance = "Directory".into();
        app.add_archival_repository(record.clone()).unwrap();
        let mut source = Source::new("Register");
        source.repository = Some("Original text".into());
        source.repository_id = Some(record.id.clone());
        app.add_source_record(source.clone()).unwrap();
        let mut ui = KinforgeApp::new();
        ui.app = Some(app);
        ui.refresh_sources();
        ui.current_tab = Tab::Sources;
        let ctx = egui::Context::default();
        apply_desktop_style(&ctx);
        let size = egui::vec2(1440., 960.);
        click(&ctx, &mut ui, size, &format!("source:select:{}", source.id));
        click(&ctx, &mut ui, size, "Edit source");
        click(&ctx, &mut ui, size, "holding:start");
        click(&ctx, &mut ui, size, "holding:add-call:0");
        click(&ctx, &mut ui, size, "holding:call:0:0");
        frame(
            &ctx,
            &mut ui,
            size,
            vec![egui::Event::Text("Shelf 7".into())],
        );
        click(&ctx, &mut ui, size, "Save source");
        assert!(ui.source_edit.is_none(), "{}", ui.status_msg);
        let mut holding = RepositoryHolding::new(record.id);
        holding.call_numbers.push(RepositoryCallNumber {
            number: "Shelf 7".into(),
            media_types: vec![],
        });
        source.set_repository_holdings(vec![holding]);
        assert_eq!(
            ui.app.as_ref().unwrap().get_source(&source.id).unwrap(),
            source
        );
    }

    #[test]
    fn structured_repository_creation_and_exact_source_link_workflow() {
        let app = Application::open_in_memory().unwrap();
        let mut source = Source::new("Synthetic register");
        source.repository = Some("Recorded archive spelling".into());
        app.add_source_record(source.clone()).unwrap();
        let mut ui = KinforgeApp::new();
        ui.app = Some(app);
        ui.refresh_sources();
        ui.current_tab = Tab::Sources;
        let ctx = egui::Context::default();
        apply_desktop_style(&ctx);
        let size = egui::vec2(1440., 960.);
        click(&ctx, &mut ui, size, "source:repositories");
        click(&ctx, &mut ui, size, "repo-record:add");
        click(&ctx, &mut ui, size, "repo-record:name");
        frame(
            &ctx,
            &mut ui,
            size,
            vec![egui::Event::Text("Synthetic archive".into())],
        );
        click(&ctx, &mut ui, size, "repo-record:save");
        assert!(ui.repository_record_edit.is_some());
        click(&ctx, &mut ui, size, "repo-record:provenance");
        frame(
            &ctx,
            &mut ui,
            size,
            vec![egui::Event::Text("Published directory".into())],
        );
        click(&ctx, &mut ui, size, "repo-record:save");
        assert!(ui.repository_record_edit.is_none(), "{}", ui.status_msg);
        let records = ui
            .app
            .as_ref()
            .unwrap()
            .database()
            .list_archival_repositories()
            .unwrap();
        assert_eq!(records.len(), 1);
        let repo = &records[0];
        assert_eq!(repo.name, "Synthetic archive");
        click(&ctx, &mut ui, size, "repository:back");
        click(&ctx, &mut ui, size, &format!("source:select:{}", source.id));
        click(&ctx, &mut ui, size, "Edit source");
        click(&ctx, &mut ui, size, "repo-record:picker");
        click(
            &ctx,
            &mut ui,
            size,
            &format!("repo-record:choose:{}", repo.id),
        );
        click(&ctx, &mut ui, size, "Save source");
        assert!(ui.source_edit.is_none(), "{}", ui.status_msg);
        source.repository_id = Some(repo.id.clone());
        assert_eq!(
            ui.app.as_ref().unwrap().get_source(&source.id).unwrap(),
            source
        );
        click(&ctx, &mut ui, size, "source:repositories");
        click(
            &ctx,
            &mut ui,
            size,
            &format!("repo-record:linked:{}", repo.id),
        );
        assert_eq!(ui.repository_identity_filter, Some(repo.id.clone()));
    }

    #[test]
    fn repository_contact_addition_requires_review_and_acknowledgment() {
        let app = Application::open_in_memory().unwrap();
        let db = app.database();
        let mut a = Source::new("Same title");
        a.repository = Some("Archive A".into());
        let mut b = a.clone();
        b.id = SourceId::new();
        for source in [&a, &b] {
            db.insert_source(source).unwrap();
        }
        let mut ui = KinforgeApp::new();
        ui.app = Some(app);
        ui.refresh_sources();
        ui.current_tab = Tab::Sources;
        let ctx = egui::Context::default();
        apply_desktop_style(&ctx);
        let size = egui::vec2(1440., 960.);
        click(&ctx, &mut ui, size, "source:repositories");
        for commit in [false, true] {
            click(&ctx, &mut ui, size, "repository:addition:0");
            click(&ctx, &mut ui, size, "repo-add:details");
            frame(
                &ctx,
                &mut ui,
                size,
                vec![egui::Event::Text("ADDR: 12 Main St".into())],
            );
            click(&ctx, &mut ui, size, "repo-add:prepare");
            assert!(ui.repository_addition.as_ref().unwrap().review.is_none());
            click(&ctx, &mut ui, size, "repo-add:provenance");
            frame(
                &ctx,
                &mut ui,
                size,
                vec![egui::Event::Text("Published directory".into())],
            );
            click(&ctx, &mut ui, size, "repo-add:prepare");
            assert!(ui.repository_addition.as_ref().unwrap().review.is_some());
            click(&ctx, &mut ui, size, "repo-add:commit");
            assert_eq!(ui.app.as_ref().unwrap().get_source(&a.id).unwrap(), a);
            if commit {
                click(&ctx, &mut ui, size, "repo-add:ack");
                click(&ctx, &mut ui, size, "repo-add:commit");
            } else {
                click(&ctx, &mut ui, size, "repo-add:cancel");
            }
            assert!(ui.repository_addition.is_none(), "{}", ui.status_msg);
        }
        let app = ui.app.as_ref().unwrap();
        let left = app.get_source(&a.id).unwrap();
        let right = app.get_source(&b.id).unwrap();
        assert_eq!(left.repository, right.repository);
        assert!(left
            .repository
            .unwrap()
            .contains("Provenance: Published directory"));
    }

    #[test]
    fn repository_directory_opens_exact_source_and_preserves_address_text() {
        let app = Application::open_in_memory().unwrap();
        let db = app.database();
        let mut a = Source::new("Same title");
        a.repository = Some("Archive A\nADDR: 12 Main St\nCITY: Town".into());
        let mut b = a.clone();
        b.id = SourceId::new();
        let mut c = Source::new("Same title");
        c.repository = Some("Archive A\nADDR: 14 Main St\nCITY: Town".into());
        for record in [&a, &b, &c] {
            db.insert_source(record).unwrap();
        }
        let mut ui = KinforgeApp::new();
        ui.app = Some(app);
        ui.refresh_sources();
        ui.current_tab = Tab::Sources;
        let ctx = egui::Context::default();
        apply_desktop_style(&ctx);
        let size = egui::vec2(1440., 960.);
        click(&ctx, &mut ui, size, "source:repositories");
        click(&ctx, &mut ui, size, "repository:search");
        frame(
            &ctx,
            &mut ui,
            size,
            vec![egui::Event::Text("12 Main".into())],
        );
        click(&ctx, &mut ui, size, "repository:group:0");
        assert_eq!(ui.repository_filter, Some(a.repository.clone()));
        frame(&ctx, &mut ui, size, vec![]);
        ACTION_RECTS.with(|rects| {
            let rects = rects.borrow();
            assert!(rects.contains_key(&format!("source:select:{}", a.id)));
            assert!(rects.contains_key(&format!("source:select:{}", b.id)));
            assert!(!rects.contains_key(&format!("source:select:{}", c.id)));
        });
        click(&ctx, &mut ui, size, &format!("source:select:{}", b.id));
        assert_eq!(ui.selected_source, Some(b.id.clone()));
        click(&ctx, &mut ui, size, "Edit source");
        assert_eq!(
            ui.source_edit.as_ref().unwrap().draft.repository,
            b.repository
        );
        click(&ctx, &mut ui, size, "Save source");
        assert!(ui.source_edit.is_none(), "{}", ui.status_msg);
        let db = ui.app.as_ref().unwrap().database();
        assert_eq!(db.get_source(&a.id).unwrap(), a);
        assert_eq!(db.get_source(&b.id).unwrap(), b);
        assert_eq!(db.get_source(&c.id).unwrap(), c);
        assert!(ui.repository_filter.is_none());
    }

    #[test]
    fn full_window_source_task_and_competing_claim_workflows() {
        let dir = std::env::temp_dir().join(format!("kf-ui-evidence-{}", PersonId::new()));
        std::fs::create_dir(&dir).unwrap();
        struct Cleanup(PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let _cleanup = Cleanup(dir.clone());
        let cfg = Config {
            database_path: dir.join("synthetic.db"),
            backup_on_open: false,
            backup_on_close: false,
            automatic_backup_minutes: 0,
            ..Default::default()
        };
        let mut ui = KinforgeApp::new();
        let app = Application::open_desktop(cfg.clone()).unwrap();
        let person = app
            .add_person(Some("Synthetic"), Some("Subject"), Sex::Unknown, None)
            .unwrap();
        ui.app = Some(app);
        ui.refresh_people();
        ui.refresh_sources();
        let ctx = egui::Context::default();
        let size = egui::vec2(1200., 800.);
        fn enter(
            ctx: &egui::Context,
            ui: &mut KinforgeApp,
            size: egui::Vec2,
            key: &str,
            value: &str,
        ) {
            click(ctx, ui, size, key);
            frame(ctx, ui, size, vec![egui::Event::Text(value.into())]);
        }

        click(&ctx, &mut ui, size, &format!("person:{}", person.id));
        assert_eq!(ui.selected_person_id, Some(person.id.clone()));
        click(&ctx, &mut ui, size, "tab:Sources");
        click(&ctx, &mut ui, size, "Add source");
        enter(&ctx, &mut ui, size, "source:title", "Invalid year draft");
        enter(&ctx, &mut ui, size, "source:year", "183x");
        click(&ctx, &mut ui, size, "Save source");
        assert!(ui.source_edit.is_some());
        assert!(ui.app.as_ref().unwrap().list_sources().unwrap().is_empty());
        assert_eq!(ui.source_edit.as_ref().unwrap().year_text, "183x");
        click(&ctx, &mut ui, size, "source:cancel");
        assert!(ui.source_edit.is_none());
        click(&ctx, &mut ui, size, "Add source");
        enter(
            &ctx,
            &mut ui,
            size,
            "source:title",
            "Synthetic original register",
        );
        enter(&ctx, &mut ui, size, "source:year", "1837");
        click(&ctx, &mut ui, size, "Save source");
        assert!(ui.source_edit.is_none(), "{}", ui.status_msg);
        let first = ui.app.as_ref().unwrap().list_sources().unwrap().remove(0);
        assert_eq!(first.title, "Synthetic original register");
        assert_eq!(first.year, Some(1837));
        click(&ctx, &mut ui, size, "Edit source");
        enter(&ctx, &mut ui, size, "source:title", " discarded");
        click(&ctx, &mut ui, size, "source:cancel");
        assert_eq!(
            ui.app.as_ref().unwrap().get_source(&first.id).unwrap(),
            first
        );

        click(&ctx, &mut ui, size, "tab:Tasks");
        click(&ctx, &mut ui, size, "Add research task");
        enter(
            &ctx,
            &mut ui,
            size,
            "task:description",
            "Compare both register copies",
        );
        click(&ctx, &mut ui, size, "Save task");
        assert!(ui.task_edit.is_none(), "{}", ui.status_msg);
        let task = ui.app.as_ref().unwrap().list_tasks().unwrap().remove(0);
        assert_eq!(task.description, "Compare both register copies");
        assert_eq!(task.person_id, Some(person.id.clone()));
        click(&ctx, &mut ui, size, "Edit task");
        enter(&ctx, &mut ui, size, "task:description", " discarded");
        click(&ctx, &mut ui, size, "task:cancel");
        assert_eq!(ui.app.as_ref().unwrap().get_task(&task.id).unwrap(), task);

        click(&ctx, &mut ui, size, "tab:Evidence");
        click(&ctx, &mut ui, size, "New claim");
        click(&ctx, &mut ui, size, "Save claim");
        assert!(ui.claim_edit.is_some());
        assert!(ui.app.as_ref().unwrap().list_claims().unwrap().is_empty());
        click(&ctx, &mut ui, size, "claim:cancel");
        click(&ctx, &mut ui, size, "New claim");
        enter(&ctx, &mut ui, size, "claim:field", "Mother");
        enter(&ctx, &mut ui, size, "claim:value", "Synthetic reading A");
        click(&ctx, &mut ui, size, "Save claim");
        assert!(ui.claim_edit.is_none(), "{}", ui.status_msg);
        let claim_a = ui.app.as_ref().unwrap().list_claims().unwrap().remove(0);
        assert_eq!(claim_a.person_id, person.id);
        assert_eq!(claim_a.source_id, first.id);
        assert_eq!(claim_a.field, "Mother");
        assert_eq!(claim_a.proposed_value, "Synthetic reading A");
        click(&ctx, &mut ui, size, "Review / edit claim");
        enter(&ctx, &mut ui, size, "claim:value", " discarded");
        click(&ctx, &mut ui, size, "claim:cancel");
        assert_eq!(
            ui.app.as_ref().unwrap().list_claims().unwrap(),
            vec![claim_a.clone()]
        );

        click(&ctx, &mut ui, size, "tab:Sources");
        click(&ctx, &mut ui, size, "Add source");
        enter(
            &ctx,
            &mut ui,
            size,
            "source:title",
            "Synthetic duplicate register",
        );
        click(&ctx, &mut ui, size, "Save source");
        assert!(ui.source_edit.is_none(), "{}", ui.status_msg);
        let second = ui
            .app
            .as_ref()
            .unwrap()
            .list_sources()
            .unwrap()
            .into_iter()
            .find(|s| s.id != first.id)
            .unwrap();
        assert_eq!(ui.selected_source, Some(second.id.clone()));
        click(&ctx, &mut ui, size, "tab:Evidence");
        click(&ctx, &mut ui, size, "New claim");
        enter(&ctx, &mut ui, size, "claim:field", "Mother");
        enter(&ctx, &mut ui, size, "claim:value", "Synthetic reading B");
        click(&ctx, &mut ui, size, "Save claim");
        assert!(ui.claim_edit.is_none(), "{}", ui.status_msg);
        let claims = ui.app.as_ref().unwrap().list_claims().unwrap();
        assert_eq!(claims.len(), 2);
        assert!(claims.contains(&claim_a));
        let claim_b = claims.iter().find(|c| c.id != claim_a.id).unwrap();
        assert_eq!(claim_b.source_id, second.id);
        assert_eq!(claim_b.proposed_value, "Synthetic reading B");
        assert_eq!(
            ui.app.as_ref().unwrap().get_person(&person.id).unwrap(),
            person
        );
        drop(ui);

        let reopened = Application::open_desktop(cfg).unwrap();
        assert_eq!(reopened.get_source(&first.id).unwrap(), first);
        assert_eq!(reopened.get_source(&second.id).unwrap(), second);
        assert_eq!(reopened.get_task(&task.id).unwrap(), task);
        assert_eq!(reopened.get_person(&person.id).unwrap(), person);
        let persisted = reopened.list_claims().unwrap();
        assert_eq!(persisted.len(), claims.len());
        assert!(claims.iter().all(|c| persisted.contains(c)));
    }
}
