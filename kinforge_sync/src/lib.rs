//! Explicit additive snapshot transfer. This is not multi-writer replication.
//! Each push publishes one immutable, atomically created generation containing
//! its manifest and complete portable archive. Existing generations are never
//! overwritten. Pull selects the newest generation in a directory, or an exact
//! generation file; divergent UUIDs abort the entire import.
use kinforge_core::calendar::UtcTimestamp;
use kinforge_core::{KinforgeError, KinforgeResult};
use kinforge_import_export::json::{ArchiveCounts, PortableArchive};
use kinforge_storage::{backup::publish_new_file, Database};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
};
use uuid::Uuid;

/// Legacy filenames, retained only to detect and protect old transfers.
pub const EXPORT_FILE: &str = "kinforge_export.json";
pub const MANIFEST_FILE: &str = "kinforge_manifest.json";
const PREFIX: &str = "kinforge_snapshot-";
const VERSION: &str = "2.2.0";

// ── Manifest ─────────────────────────────────────────────────────────────────

/// Record counts stored in the manifest after a push.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ManifestCounts {
    pub people: usize,
    pub events: usize,
    pub sources: usize,
    pub relationships: usize,
    pub places: usize,
    pub citations: usize,
    pub media: usize,
    pub media_links: usize,
    pub tasks: usize,
    #[serde(default)]
    pub originals: usize,
    #[serde(default)]
    pub claims: usize,
    #[serde(default)]
    pub research_cases: usize,
    #[serde(default)]
    pub jurisdictions: usize,
    #[serde(default)]
    pub locality_assertions: usize,
    #[serde(default)]
    pub person_groups: usize,
    #[serde(default)]
    pub person_group_members: usize,
    #[serde(default)]
    pub archival_repositories: usize,
}

/// Metadata embedded in the same immutable snapshot as the archive.
///
/// The manifest lets a recipient quickly compare local vs remote counts
/// without parsing the full JSON export.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncManifest {
    /// Opaque identifier for the device that last pushed to this directory.
    pub device_id: String,
    /// UTC timestamp of the most recent push.
    pub pushed_at: UtcTimestamp,
    /// Version tag for the export format.
    pub export_version: String,
    /// Record counts at the time of the push.
    pub counts: ManifestCounts,
}

// ── Result types ──────────────────────────────────────────────────────────────

/// Summary returned after a push or pull operation.
#[derive(Debug, Default)]
pub struct SyncResult {
    pub records_pushed: usize,
    pub records_pulled: usize,
    /// Records skipped because they already existed locally (additive merge).
    pub duplicates_skipped: usize,
    pub conflicts: usize,
    pub snapshot_path: Option<PathBuf>,
}

/// Advisory exact-identity reconciliation of a particular snapshot generation.
#[derive(Debug)]
pub struct SyncPreview {
    pub snapshot_path: PathBuf,
    pub records_to_add: usize,
    pub identical_records: usize,
}

/// Local-vs-remote comparison returned by `sync_status`.
#[derive(Debug)]
pub struct SyncStatus {
    pub local_people: usize,
    pub local_events: usize,
    pub local_sources: usize,
    pub local_relationships: usize,
    /// People count in the remote manifest (0 if no manifest).
    pub remote_people: usize,
    /// Events count in the remote manifest (0 if no manifest).
    pub remote_events: usize,
    /// Sources count in the remote manifest (0 if no manifest).
    pub remote_sources: usize,
    /// Relationships count in the remote manifest (0 if no manifest).
    pub remote_relationships: usize,
    /// UTC timestamp of the last remote push, if a manifest exists.
    pub remote_pushed_at: Option<UtcTimestamp>,
    /// Device ID of the last remote push, if a manifest exists.
    pub remote_device_id: Option<String>,
}

// ── Trait (extension point) ───────────────────────────────────────────────────

/// Trait implemented by sync backends (file-system, network, …).
pub trait SyncBackend: Send + Sync {
    /// Human-readable name of this backend.
    fn name(&self) -> &str;

    /// Push local database to the backend.
    fn push(&self, db: &Database) -> KinforgeResult<SyncResult>;

    /// Pull remote data from the backend into the local database (additive only).
    fn pull(&self, db: &Database) -> KinforgeResult<SyncResult>;

    /// Compare local state against the remote manifest.
    fn status(&self, db: &Database) -> KinforgeResult<SyncStatus>;
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Bundle {
    manifest: SyncManifest,
    archive: PortableArchive,
}

fn error(message: impl Into<String>) -> KinforgeError {
    KinforgeError::ImportExport(message.into())
}

fn counts(c: &ArchiveCounts) -> ManifestCounts {
    ManifestCounts {
        people: c.people,
        events: c.events,
        sources: c.sources,
        relationships: c.relationships,
        places: c.places,
        citations: c.citations,
        media: c.media,
        media_links: c.media_links,
        tasks: c.tasks,
        originals: c.originals,
        claims: c.claims,
        research_cases: c.research_cases,
        jurisdictions: c.jurisdictions,
        locality_assertions: c.locality_assertions,
        person_groups: c.person_groups,
        person_group_members: c.person_group_members,
        archival_repositories: c.archival_repositories,
    }
}

fn generation_name(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
        return false;
    };
    let Some(stem) = name
        .strip_prefix(PREFIX)
        .and_then(|s| s.strip_suffix(".json"))
    else {
        return false;
    };
    let Some((stamp, id)) = stem.split_once('_') else {
        return false;
    };
    stamp.len() == 23 && stamp.bytes().all(|c| c.is_ascii_digit()) && Uuid::parse_str(id).is_ok()
}

pub struct FileSyncBackend {
    pub sync_dir: PathBuf,
    pub device_id: String,
}

impl FileSyncBackend {
    pub fn new(sync_dir: impl Into<PathBuf>) -> Self {
        Self {
            sync_dir: sync_dir.into(),
            device_id: Uuid::new_v4().to_string(),
        }
    }

    pub fn with_device_id(sync_dir: impl Into<PathBuf>, device_id: impl Into<String>) -> Self {
        Self {
            sync_dir: sync_dir.into(),
            device_id: device_id.into(),
        }
    }

    fn latest_path(&self) -> KinforgeResult<Option<PathBuf>> {
        // Explicit file selection is supported for older/conflicting generations.
        if self.sync_dir.is_file() {
            if !generation_name(&self.sync_dir) {
                return Err(error(
                    "Select a Kinforge snapshot generation, not a legacy JSON file",
                ));
            }
            return Ok(Some(self.sync_dir.clone()));
        }
        if !self.sync_dir.try_exists()? {
            return Ok(None);
        }
        let mut paths = Vec::new();
        for entry in fs::read_dir(&self.sync_dir)? {
            let entry = entry?;
            if generation_name(&entry.path()) {
                if !entry.file_type()?.is_file() {
                    return Err(error("Snapshot generation must be a regular file"));
                }
                paths.push(entry.path());
            }
        }
        paths.sort();
        if let Some(path) = paths.pop() {
            return Ok(Some(path));
        }
        if self.sync_dir.join(EXPORT_FILE).try_exists()?
            || self.sync_dir.join(MANIFEST_FILE).try_exists()?
        {
            return Err(error("Legacy sync files are preserved but cannot be safely auto-merged. Review and import the legacy archive explicitly into a separate database, then push a new generation."));
        }
        Ok(None)
    }

    fn read_bundle(&self) -> KinforgeResult<Option<(PathBuf, Bundle)>> {
        let Some(path) = self.latest_path()? else {
            return Ok(None);
        };
        let bundle: Bundle =
            serde_json::from_reader(std::io::BufReader::new(fs::File::open(&path)?))
                .map_err(|e| error(format!("Invalid snapshot {}: {e}", path.display())))?;
        if bundle.manifest.export_version != VERSION
            && bundle.manifest.export_version != "2.0.0"
            && bundle.manifest.export_version != "2.1.0"
        {
            return Err(error(format!(
                "Unsupported sync version {}",
                bundle.manifest.export_version
            )));
        }
        if counts(&bundle.archive.counts()) != bundle.manifest.counts {
            return Err(error("Snapshot manifest counts do not match its archive"));
        }
        Ok(Some((path, bundle)))
    }

    /// Check the selected generation without inserting records.
    /// Conflicts fail closed; insertion constraints are checked on pull.
    pub fn preview_pull(&self, db: &Database) -> KinforgeResult<SyncPreview> {
        let (snapshot_path, mut bundle) = self
            .read_bundle()?
            .ok_or_else(|| error("No snapshot generation found"))?;
        let stats = bundle.archive.preview_additive(db)?;
        Ok(SyncPreview {
            snapshot_path,
            records_to_add: stats.inserted,
            identical_records: stats.identical,
        })
    }

    pub fn read_manifest(&self) -> KinforgeResult<Option<SyncManifest>> {
        Ok(self.read_bundle()?.map(|(_, bundle)| bundle.manifest))
    }
}

impl SyncBackend for FileSyncBackend {
    fn name(&self) -> &str {
        "file-snapshot"
    }

    fn push(&self, db: &Database) -> KinforgeResult<SyncResult> {
        fs::create_dir_all(&self.sync_dir)?;
        let archive = PortableArchive::snapshot(db)?;
        let c = archive.counts();
        let now = UtcTimestamp::now();
        let manifest = SyncManifest {
            device_id: self.device_id.clone(),
            pushed_at: now,
            export_version: VERSION.into(),
            counts: counts(&c),
        };
        let bundle = Bundle { manifest, archive };
        let path = self.sync_dir.join(format!(
            "{PREFIX}{}_{}.json",
            now.generation_stamp(),
            Uuid::new_v4()
        ));
        publish_new_file(&path, |file| {
            serde_json::to_writer(file, &bundle).map_err(|e| error(e.to_string()))
        })?;
        Ok(SyncResult {
            records_pushed: c.total(),
            snapshot_path: Some(path),
            ..Default::default()
        })
    }

    fn pull(&self, db: &Database) -> KinforgeResult<SyncResult> {
        let (path, bundle) = self
            .read_bundle()?
            .ok_or_else(|| error("No snapshot generation found"))?;
        let merged = bundle.archive.merge_additive(db)?;
        Ok(SyncResult {
            records_pulled: merged.inserted,
            duplicates_skipped: merged.identical,
            snapshot_path: Some(path),
            ..Default::default()
        })
    }

    fn status(&self, db: &Database) -> KinforgeResult<SyncStatus> {
        let (local_people, local_events, local_sources, local_relationships) = db.atomic(|| {
            Ok((
                db.list_people()?.len(),
                db.list_all_events()?.len(),
                db.list_sources()?.len(),
                db.list_all_relationships()?.len(),
            ))
        })?;
        let manifest = self.read_manifest()?;
        Ok(SyncStatus {
            local_people,
            local_events,
            local_sources,
            local_relationships,
            remote_people: manifest.as_ref().map_or(0, |m| m.counts.people),
            remote_events: manifest.as_ref().map_or(0, |m| m.counts.events),
            remote_sources: manifest.as_ref().map_or(0, |m| m.counts.sources),
            remote_relationships: manifest.as_ref().map_or(0, |m| m.counts.relationships),
            remote_pushed_at: manifest.as_ref().map(|m| m.pushed_at),
            remote_device_id: manifest.map(|m| m.device_id),
        })
    }
}

pub fn sync_push(db: &Database, sync_dir: &Path, device_id: &str) -> KinforgeResult<SyncResult> {
    FileSyncBackend::with_device_id(sync_dir, device_id).push(db)
}
pub fn sync_pull(db: &Database, sync_dir: &Path) -> KinforgeResult<SyncResult> {
    FileSyncBackend::new(sync_dir).pull(db)
}
pub fn sync_status(db: &Database, sync_dir: &Path) -> KinforgeResult<SyncStatus> {
    FileSyncBackend::new(sync_dir).status(db)
}

#[cfg(test)]
mod tests {
    use super::*;
    use kinforge_app::Application;
    use kinforge_core::models::Sex;
    use std::env;

    struct TestDir(PathBuf);
    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    impl std::ops::Deref for TestDir {
        type Target = Path;
        fn deref(&self) -> &Path {
            &self.0
        }
    }
    fn temp_sync_dir() -> TestDir {
        let dir = env::temp_dir()
            .join("kinforge_sync_tests")
            .join(Uuid::new_v4().to_string());
        fs::create_dir_all(&dir).unwrap();
        TestDir(dir)
    }

    fn app() -> Application {
        Application::open_in_memory().unwrap()
    }

    // ── Test 1: push creates both files ──────────────────────────────────────

    #[test]
    fn push_creates_export_and_manifest() {
        let a = app();
        a.add_person(Some("Alice"), Some("Smith"), Sex::Female, None)
            .unwrap();

        let sync_dir = temp_sync_dir();
        let backend = FileSyncBackend::with_device_id(sync_dir.to_path_buf(), "test-device-1");
        let result = backend.push(a.database()).unwrap();

        assert!(result.snapshot_path.as_ref().unwrap().is_file());
        assert_eq!(fs::read_dir(&*sync_dir).unwrap().count(), 1);
        assert!(!sync_dir.join(EXPORT_FILE).exists());
        assert!(result.records_pushed >= 1);
    }

    // ── Test 2: manifest round-trip ───────────────────────────────────────────

    #[test]
    fn structured_repository_sync_preserves_identity_and_manifest_counts() {
        use kinforge_core::models::{
            RepositoryCallNumber, RepositoryHolding, RepositoryId, RepositoryRecord, Source,
        };
        let src = app();
        let mut repo = RepositoryRecord::new("Synthetic archive");
        repo.provenance = "Directory".into();
        repo.postal_code = "00123".into();
        src.add_archival_repository(repo.clone()).unwrap();
        let mut other = repo.clone();
        other.id = RepositoryId::new();
        other.street_address = "Second archive".into();
        src.add_archival_repository(other.clone()).unwrap();
        let mut source = Source::new("Register");
        source.repository = Some("Original text".into());
        let mut holding = RepositoryHolding::new(other.id.clone());
        holding.call_numbers.push(RepositoryCallNumber {
            number: "Shelf 12".into(),
            media_types: vec!["microfilm".into()],
        });
        source.set_repository_holdings(vec![RepositoryHolding::new(repo.id.clone()), holding]);
        src.add_source_record(source.clone()).unwrap();
        let dir = temp_sync_dir();
        let backend = FileSyncBackend::with_device_id(dir.to_path_buf(), "repo-device");
        backend.push(src.database()).unwrap();
        assert_eq!(
            backend
                .read_manifest()
                .unwrap()
                .unwrap()
                .counts
                .archival_repositories,
            2
        );
        let dst = app();
        backend.pull(dst.database()).unwrap();
        assert_eq!(
            dst.database().get_archival_repository(&repo.id).unwrap(),
            repo
        );
        assert_eq!(dst.get_source(&source.id).unwrap(), source);
        assert_eq!(
            dst.database().get_archival_repository(&other.id).unwrap(),
            other
        );
        assert_eq!(backend.pull(dst.database()).unwrap().records_pulled, 0);
    }

    #[test]
    fn manifest_round_trip() {
        let a = app();
        a.add_person(Some("Bob"), Some("Jones"), Sex::Male, None)
            .unwrap();

        let sync_dir = temp_sync_dir();
        let backend = FileSyncBackend::with_device_id(sync_dir.to_path_buf(), "device-abc");
        backend.push(a.database()).unwrap();

        let manifest = backend
            .read_manifest()
            .unwrap()
            .expect("manifest should exist");
        assert_eq!(manifest.device_id, "device-abc");
        assert_eq!(manifest.counts.people, 1);
    }

    // ── Test 3: pull imports records into a fresh database ───────────────────

    #[test]
    fn pull_imports_records() {
        let src = app();
        src.add_person(Some("Carol"), Some("White"), Sex::Female, None)
            .unwrap();
        src.add_person(Some("Dan"), Some("Black"), Sex::Male, None)
            .unwrap();

        let sync_dir = temp_sync_dir();
        let backend = FileSyncBackend::with_device_id(sync_dir.to_path_buf(), "src-device");
        backend.push(src.database()).unwrap();

        let dst = app();
        let result = backend.pull(dst.database()).unwrap();

        assert!(
            result.records_pulled >= 2,
            "expected at least 2 people pulled"
        );
        let people = dst.list_people().unwrap();
        assert_eq!(people.len(), 2);
    }

    // ── Test 4: pull is additive — existing records not duplicated ────────────

    #[test]
    fn pull_is_additive_no_duplicates() {
        let src = app();
        src.add_person(Some("Eve"), Some("Green"), Sex::Female, None)
            .unwrap();

        let sync_dir = temp_sync_dir();
        let backend = FileSyncBackend::with_device_id(sync_dir.to_path_buf(), "src-device");
        backend.push(src.database()).unwrap();

        // Pull once — imports 1 person.
        let dst = app();
        let r1 = backend.pull(dst.database()).unwrap();
        assert_eq!(r1.records_pulled, 1);
        assert_eq!(r1.duplicates_skipped, 0);

        // Pull again — person already exists, should be skipped.
        let r2 = backend.pull(dst.database()).unwrap();
        assert_eq!(r2.records_pulled, 0);
        assert_eq!(r2.duplicates_skipped, 1);

        let people = dst.list_people().unwrap();
        assert_eq!(people.len(), 1, "duplicate record created on second pull");
    }

    // ── Test 5: status reflects remote manifest counts ────────────────────────

    #[test]
    fn status_shows_remote_counts() {
        let src = app();
        src.add_person(Some("Frank"), Some("Blue"), Sex::Male, None)
            .unwrap();
        src.add_person(Some("Gina"), Some("Red"), Sex::Female, None)
            .unwrap();

        let sync_dir = temp_sync_dir();
        let backend = FileSyncBackend::with_device_id(sync_dir.to_path_buf(), "status-device");
        backend.push(src.database()).unwrap();

        // A different local DB with only 1 person.
        let local = app();
        local
            .add_person(Some("Hank"), Some("Grey"), Sex::Male, None)
            .unwrap();

        let status = backend.status(local.database()).unwrap();
        assert_eq!(status.local_people, 1);
        assert_eq!(status.remote_people, 2);
        assert_eq!(status.remote_device_id.as_deref(), Some("status-device"));
        assert!(status.remote_pushed_at.is_some());
    }

    #[test]
    fn generations_preserve_old_bytes_and_explicit_selection() {
        let src = app();
        src.add_person(Some("First"), Some("Record"), Sex::Unknown, None)
            .unwrap();
        let dir = temp_sync_dir();
        let backend = FileSyncBackend::new(dir.to_path_buf());
        let first = backend.push(src.database()).unwrap().snapshot_path.unwrap();
        let old = fs::read(&first).unwrap();
        src.add_person(Some("Second"), Some("Record"), Sex::Unknown, None)
            .unwrap();
        let second = backend.push(src.database()).unwrap().snapshot_path.unwrap();
        assert_ne!(first, second);
        assert_eq!(fs::read(&first).unwrap(), old);
        assert_eq!(backend.read_manifest().unwrap().unwrap().counts.people, 2);
        let dst = app();
        FileSyncBackend::new(first).pull(dst.database()).unwrap();
        assert_eq!(dst.list_people().unwrap().len(), 1);
        backend.pull(dst.database()).unwrap();
        assert_eq!(dst.list_people().unwrap().len(), 2);
    }

    #[test]
    fn full_metadata_and_hierarchical_places_transfer() {
        use kinforge_core::models::*;
        let src = app();
        let p = src
            .add_person(Some("Research"), Some("Person"), Sex::Unknown, None)
            .unwrap();
        let parent = Place::new("Z parent");
        let mut child = Place::new("A child");
        child.parent_id = Some(parent.id.clone());
        src.database().insert_place(&parent).unwrap();
        src.database().insert_place(&child).unwrap();
        let assertion = LocalityAssertion {
            id: LocalityAssertionId::new(),
            place_id: child.id.clone(),
            value: LocalityValue::Name {
                text: "Historic child name".into(),
                language: None,
            },
            from: None,
            to: None,
            provenance: "Synthetic register".into(),
            notes: None,
        };
        src.add_locality_assertion(&child, &assertion).unwrap();

        let ev = src
            .add_event(p.id.clone(), EventType::Birth, None, None, None)
            .unwrap();
        let source = Source::new("Register");
        src.database().insert_source(&source).unwrap();
        let cit = Citation::new(source.id.clone(), ev.id.clone());
        src.database().insert_citation(&cit).unwrap();
        let media = Media::new("Scan", MediaType::Document);
        src.database().insert_media(&media).unwrap();
        let link = MediaLink::new(media.id.clone(), MediaEntityType::Event, ev.id.as_str());
        src.database().insert_media_link(&link).unwrap();
        let mut task = Task::new("Review source");
        task.person_id = Some(p.id.clone());
        src.database().insert_task(&task).unwrap();
        let dir = temp_sync_dir();
        let backend = FileSyncBackend::new(dir.to_path_buf());
        let pushed = backend.push(src.database()).unwrap();
        let dst = app();
        let pulled = backend.pull(dst.database()).unwrap();
        assert_eq!(pushed.records_pushed, 10);
        assert_eq!(
            backend
                .read_manifest()
                .unwrap()
                .unwrap()
                .counts
                .locality_assertions,
            1
        );
        assert_eq!(
            dst.database().list_locality_assertions().unwrap(),
            vec![assertion]
        );
        assert_eq!(pulled.records_pulled, pushed.records_pushed);
        assert_eq!(dst.database().get_place(&child.id).unwrap(), child);
        assert_eq!(dst.database().list_all_citations().unwrap(), vec![cit]);
        assert_eq!(dst.database().list_tasks().unwrap(), vec![task]);
        assert_eq!(
            dst.database()
                .list_media_links_for_media(&media.id)
                .unwrap(),
            vec![link]
        );
        assert_eq!(backend.pull(dst.database()).unwrap().duplicates_skipped, 10);
    }

    #[test]
    fn divergent_uuid_aborts_without_importing_other_records() {
        let src = app();
        let mut p = src
            .add_person(Some("Original"), Some("Name"), Sex::Unknown, None)
            .unwrap();
        let dir = temp_sync_dir();
        let backend = FileSyncBackend::new(dir.to_path_buf());
        backend.push(src.database()).unwrap();
        let dst = app();
        backend.pull(dst.database()).unwrap();
        p.notes = Some("New remote evidence".into());
        src.update_person(p.clone()).unwrap();
        src.add_person(Some("Additional"), Some("Person"), Sex::Unknown, None)
            .unwrap();
        backend.push(src.database()).unwrap();
        assert!(backend
            .pull(dst.database())
            .unwrap_err()
            .to_string()
            .contains("Conflicting"));
        assert_eq!(dst.list_people().unwrap().len(), 1);
        assert_eq!(dst.get_person(&p.id).unwrap().notes, None);
    }

    #[test]
    fn invalid_manifest_and_legacy_files_fail_closed() {
        let src = app();
        let dir = temp_sync_dir();
        let backend = FileSyncBackend::new(dir.to_path_buf());
        let legacy = dir.join(EXPORT_FILE);
        fs::write(&legacy, b"legacy preserved").unwrap();
        let dst = app();
        assert!(backend.pull(dst.database()).is_err());
        let path = backend.push(src.database()).unwrap().snapshot_path.unwrap();
        assert_eq!(fs::read(&legacy).unwrap(), b"legacy preserved");
        let mut bundle: Bundle = serde_json::from_reader(fs::File::open(&path).unwrap()).unwrap();
        bundle.manifest.counts.people += 1;
        fs::write(&path, serde_json::to_vec(&bundle).unwrap()).unwrap();
        assert!(backend.pull(dst.database()).is_err());
        assert!(dst.list_people().unwrap().is_empty());
    }

    #[test]
    fn preview_reports_exact_additions_without_writes_and_detects_later_conflict() {
        let source = app();
        let first = source
            .add_person(Some("Same"), None, Sex::Unknown, None)
            .unwrap();
        let second = source
            .add_person(Some("Same"), None, Sex::Unknown, None)
            .unwrap();
        let destination = app();
        destination.database().insert_person(&first).unwrap();
        let dir = temp_sync_dir();
        let backend = FileSyncBackend::new(dir.to_path_buf());
        let path = backend
            .push(source.database())
            .unwrap()
            .snapshot_path
            .unwrap();
        let exact = FileSyncBackend::new(path.clone());
        let preview = exact.preview_pull(destination.database()).unwrap();
        assert_eq!(preview.snapshot_path, path);
        assert_eq!(preview.records_to_add, 1);
        assert_eq!(preview.identical_records, 1);
        assert_eq!(destination.list_people().unwrap(), vec![first.clone()]);
        let mut changed = first.clone();
        changed.notes = Some("Independent research".into());
        destination.database().update_person(&changed).unwrap();
        assert!(exact.preview_pull(destination.database()).is_err());
        assert!(exact.pull(destination.database()).is_err());
        assert_eq!(destination.list_people().unwrap(), vec![changed]);
        destination.database().update_person(&first).unwrap();
        assert_eq!(
            exact.pull(destination.database()).unwrap().records_pulled,
            1
        );
        assert_eq!(destination.get_person(&second.id).unwrap(), second);
        let repeat = exact.preview_pull(destination.database()).unwrap();
        assert_eq!(repeat.records_to_add, 0);
        assert_eq!(repeat.identical_records, 2);
    }

    #[test]
    fn legacy_snapshot_versions_remain_readable_by_typed_archive() {
        let source = app();
        let person = source
            .add_person(Some("Legacy"), None, Sex::Unknown, None)
            .unwrap();
        let dir = temp_sync_dir();
        let backend = FileSyncBackend::new(dir.to_path_buf());
        let path = backend
            .push(source.database())
            .unwrap()
            .snapshot_path
            .unwrap();
        let mut bundle: serde_json::Value =
            serde_json::from_reader(fs::File::open(&path).unwrap()).unwrap();
        for version in ["2.0.0", "2.1.0"] {
            bundle["manifest"]["export_version"] = version.into();
            let counts = bundle["manifest"]["counts"].as_object_mut().unwrap();
            counts.remove("person_groups");
            counts.remove("person_group_members");
            if version == "2.0.0" {
                counts.remove("jurisdictions");
            }
            fs::write(&path, serde_json::to_vec(&bundle).unwrap()).unwrap();
            let destination = app();
            assert_eq!(
                backend
                    .preview_pull(destination.database())
                    .unwrap()
                    .records_to_add,
                1
            );
            assert_eq!(
                backend.pull(destination.database()).unwrap().records_pulled,
                1
            );
            assert_eq!(destination.get_person(&person.id).unwrap(), person);
        }
    }

    #[test]
    fn duplicate_archive_fields_are_rejected_before_additive_transfer() {
        let source = app();
        source
            .add_person(Some("Imported"), None, Sex::Unknown, None)
            .unwrap();
        let dir = temp_sync_dir();
        let backend = FileSyncBackend::new(dir.to_path_buf());
        let path = backend
            .push(source.database())
            .unwrap()
            .snapshot_path
            .unwrap();
        let destination = app();
        let existing = destination
            .add_person(Some("Existing"), None, Sex::Unknown, None)
            .unwrap();
        let original = fs::read_to_string(&path).unwrap();
        let altered = original.replacen("\"archive\":{", "\"archive\":{\"version\":\"0.1.0\",", 1);
        assert_ne!(original, altered);
        fs::write(&path, altered).unwrap();
        assert!(backend.read_manifest().is_err());
        assert!(backend.pull(destination.database()).is_err());
        assert_eq!(destination.list_people().unwrap(), vec![existing]);
    }

    #[test]
    fn managed_originals_are_transferred_and_corruption_is_rejected() {
        use kinforge_core::models::*;
        use kinforge_storage::originals::ManagedOriginal;
        let src = app();
        let media = Media::new("Register image", MediaType::Photo);
        src.database().insert_media(&media).unwrap();
        let original = ManagedOriginal::new(
            media.id.clone(),
            "register.png".into(),
            vec![0, 255, 13, 10, 42],
        )
        .unwrap();
        src.database().insert_original(&original).unwrap();
        let dir = temp_sync_dir();
        let backend = FileSyncBackend::new(dir.to_path_buf());
        let result = backend.push(src.database()).unwrap();
        assert_eq!(result.records_pushed, 2);
        let dst = app();
        assert_eq!(backend.pull(dst.database()).unwrap().records_pulled, 2);
        assert_eq!(dst.database().get_original(&media.id).unwrap(), original);
        assert_eq!(backend.pull(dst.database()).unwrap().duplicates_skipped, 2);
        let path = result.snapshot_path.unwrap();
        let mut bundle: serde_json::Value =
            serde_json::from_reader(fs::File::open(&path).unwrap()).unwrap();
        bundle["archive"]["originals"][0]["bytes"] = serde_json::Value::String("AAAA".into());
        fs::write(&path, serde_json::to_vec(&bundle).unwrap()).unwrap();
        let other = app();
        assert!(backend.pull(other.database()).is_err());
        assert!(other.database().list_media().unwrap().is_empty());
    }

    #[test]
    fn independent_claims_transfer_and_divergent_assessment_is_atomic() {
        use kinforge_core::models::*;
        let src = app();
        let p = src
            .add_person(Some("Subject"), None, Sex::Unknown, None)
            .unwrap();
        let source = src
            .add_source("Register", None, None, None, None, None)
            .unwrap();
        let mut c = EvidenceClaim::new(p.id.clone(), source.id.clone());
        c.field = "Mother".into();
        c.proposed_value = "Reading A".into();
        src.create_claim(c.clone()).unwrap();
        let dir = temp_sync_dir();
        let backend = FileSyncBackend::new(dir.to_path_buf());
        assert_eq!(backend.push(src.database()).unwrap().records_pushed, 3);
        let dst = app();
        assert_eq!(backend.pull(dst.database()).unwrap().records_pulled, 3);
        assert_eq!(dst.list_claims().unwrap(), vec![c.clone()]);
        let mut revised = c.clone();
        revised.status = ClaimStatus::Rejected;
        revised.rationale = Some("Conflicting original record".into());
        src.update_claim_checked(&c, revised).unwrap();
        src.add_person(Some("New"), None, Sex::Unknown, None)
            .unwrap();
        backend.push(src.database()).unwrap();
        assert!(backend.pull(dst.database()).is_err());
        assert_eq!(dst.list_claims().unwrap(), vec![c]);
        assert_eq!(dst.list_people().unwrap().len(), 1);
    }
}
