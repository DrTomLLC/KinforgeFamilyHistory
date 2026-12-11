//! Exercise the actual file-backed startup migration and recovery barrier.
use kinforge_app::Application;
use kinforge_config::Config;
use kinforge_core::models::*;
use std::path::{Path, PathBuf};

struct Fixture(PathBuf);
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
impl Fixture {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("kf-v20-migration-{}", PersonId::new()));
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }
}

fn version(path: &Path) -> i64 {
    let conn =
        rusqlite::Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .unwrap();
    conn.query_row("SELECT MAX(version) FROM schema_version", [], |r| r.get(0))
        .unwrap()
}

#[test]
fn protected_startup_migration_restores_exact_schema19_preimage() {
    let f = Fixture::new();
    let config = Config {
        database_path: f.0.join("family.db"),
        backup_on_open: false,
        ..Default::default()
    };
    let path = &config.database_path;
    let app = Application::open_desktop(config.clone()).unwrap();
    let place = Place::new("Synthetic locality");
    app.database().insert_place(&place).unwrap();
    let person = Person::new(Sex::Unknown);
    app.database().insert_person(&person).unwrap();
    let mut event = Event::new(EventType::Birth, person.id.clone());
    event.place_id = Some(place.id.clone());
    event.notes = Some("Original register wording".into());
    app.database().insert_event(&event).unwrap();
    let evidence = JurisdictionRecord {
        id: JurisdictionId::new(),
        place_id: place.id.clone(),
        from: kinforge_core::calendar::CivilDate::parse_iso("1800-01-01").unwrap(),
        to: kinforge_core::calendar::CivilDate::parse_iso("1900-01-01").unwrap(),
        category: "Civil".into(),
        name: "Synthetic district".into(),
        provenance: "Register, page 10".into(),
    };
    app.add_jurisdiction_evidence(&evidence).unwrap();
    let recovery = app.recovery_directory().unwrap();
    drop(app);
    // Reconstruct only the v19 index layout in this disposable fixture.
    let writer = rusqlite::Connection::open(path).unwrap();
    writer.execute_batch("DROP TABLE locality_assertions; DROP TABLE repository_holdings; DROP INDEX idx_sources_repository; ALTER TABLE sources DROP COLUMN repository_id; DROP TABLE archival_repositories; DROP INDEX idx_events_place; DROP INDEX idx_places_parent; DROP INDEX idx_places_name; DELETE FROM schema_version WHERE version>=20;").unwrap();
    assert_eq!(version(path), 19);
    assert!(Application::open_existing_desktop(config.clone()).is_err());
    assert!(Application::open_existing_read_only(config.clone()).is_err());
    assert_eq!(version(path), 19);
    assert!(!recovery.exists());
    // A failed mandatory recovery must prevent migration even when ordinary
    // startup backups are disabled.
    std::fs::create_dir_all(recovery.parent().unwrap()).unwrap();
    std::fs::write(&recovery, b"not a recovery directory").unwrap();
    assert!(Application::open_existing_migrating_desktop(config.clone()).is_err());
    assert_eq!(version(path), 19);
    std::fs::remove_file(&recovery).unwrap();
    // Keep a connection with a committed WAL write open through startup.
    writer
        .execute(
            "UPDATE events SET notes=?1 WHERE id=?2",
            rusqlite::params!["Later verified register wording", event.id.as_str()],
        )
        .unwrap();
    event.notes = Some("Later verified register wording".into());
    let app = Application::open_existing_migrating_desktop(config.clone()).unwrap();
    assert_eq!(version(path), 23);
    assert_eq!(app.database().get_person(&person.id).unwrap(), person);
    assert_eq!(app.database().get_place(&place.id).unwrap(), place);
    assert_eq!(app.database().get_event(&event.id).unwrap(), event);
    assert_eq!(
        app.database()
            .list_jurisdictions_for_place(&place.id)
            .unwrap(),
        vec![evidence.clone()]
    );
    let points = app.recovery_details().unwrap().points;
    assert_eq!(points.len(), 1);
    assert_eq!(points[0].path.extension().unwrap(), "kfr");
    let restored = f.0.join("restored.db");
    kinforge_storage::recovery::restore(&points[0].path, &restored).unwrap();
    assert_eq!(version(&restored), 19);
    assert!(kinforge_storage::backup::needs_migration(&restored).unwrap());
    let restored_db = kinforge_storage::Database::open(&restored).unwrap();
    assert_eq!(restored_db.get_person(&person.id).unwrap(), person);
    assert_eq!(restored_db.get_place(&place.id).unwrap(), place);
    assert_eq!(restored_db.get_event(&event.id).unwrap(), event);
    assert_eq!(
        restored_db.list_jurisdictions_for_place(&place.id).unwrap(),
        vec![evidence]
    );
    drop(restored_db);
    drop(app);
    drop(writer);
    let app = Application::open_existing_migrating_desktop(config).unwrap();
    assert_eq!(app.recovery_details().unwrap().points.len(), 1);
}

#[test]
fn protected_schema20_upgrade_preserves_verbatim_unlinked_repository_text() {
    let f = Fixture::new();
    let config = Config {
        database_path: f.0.join("family.db"),
        backup_on_open: false,
        ..Default::default()
    };
    let path = &config.database_path;
    let app = Application::open_desktop(config.clone()).unwrap();
    let source = app
        .add_source(
            "Register",
            None,
            None,
            None,
            Some("Archive original name\nADDR: 12 Main St\nCALN: R 12"),
            None,
        )
        .unwrap();
    drop(app);
    let writer = rusqlite::Connection::open(path).unwrap();
    writer.execute_batch("DROP TABLE locality_assertions; DROP TABLE repository_holdings; DROP INDEX idx_sources_repository; ALTER TABLE sources DROP COLUMN repository_id; DROP TABLE archival_repositories; DELETE FROM schema_version WHERE version>=21;").unwrap();
    assert_eq!(version(path), 20);
    assert!(Application::open_existing_desktop(config.clone()).is_err());
    let app = Application::open_desktop(config.clone()).unwrap();
    assert_eq!(version(path), 23);
    assert_eq!(app.get_source(&source.id).unwrap(), source);
    assert!(app
        .database()
        .list_archival_repositories()
        .unwrap()
        .is_empty());
    let points = app.recovery_details().unwrap().points;
    assert_eq!(points.len(), 1);
    let restored = f.0.join("restored.db");
    kinforge_storage::recovery::restore(&points[0].path, &restored).unwrap();
    assert_eq!(version(&restored), 20);
    let db = kinforge_storage::Database::open(&restored).unwrap();
    assert_eq!(db.get_source(&source.id).unwrap(), source);
}

#[test]
fn protected_schema21_upgrade_preserves_primary_link_without_inventing_holdings() {
    let f = Fixture::new();
    let config = Config {
        database_path: f.0.join("family.db"),
        backup_on_open: false,
        ..Default::default()
    };
    let path = &config.database_path;
    let app = Application::open_desktop(config.clone()).unwrap();
    let mut repo = RepositoryRecord::new("Archive");
    repo.provenance = "Directory".into();
    app.add_archival_repository(repo.clone()).unwrap();
    let mut source = Source::new("Register");
    source.repository_id = Some(repo.id.clone());
    source.repository = Some("CALN: Original 1".into());
    app.add_source_record(source.clone()).unwrap();
    drop(app);
    let writer = rusqlite::Connection::open(path).unwrap();
    writer
        .execute_batch(
            "DROP TABLE locality_assertions; DROP TABLE repository_holdings; DELETE FROM schema_version WHERE version>=22;",
        )
        .unwrap();
    assert_eq!(version(path), 21);
    let app = Application::open_desktop(config.clone()).unwrap();
    assert_eq!(version(path), 23);
    assert_eq!(app.get_source(&source.id).unwrap(), source);
    let points = app.recovery_details().unwrap().points;
    assert_eq!(points.len(), 1);
    let restored = f.0.join("restored.db");
    kinforge_storage::recovery::restore(&points[0].path, &restored).unwrap();
    assert_eq!(version(&restored), 21);
    let db = kinforge_storage::Database::open(&restored).unwrap();
    assert_eq!(db.get_source(&source.id).unwrap(), source);
    assert_eq!(db.get_archival_repository(&repo.id).unwrap(), repo);
}

#[test]
fn existing_migration_opener_refuses_missing_and_unrelated_database_without_initialization() {
    let f = Fixture::new();
    let missing = f.0.join("missing.db");
    let config = Config {
        database_path: missing.clone(),
        backup_on_open: false,
        ..Default::default()
    };
    assert!(Application::open_existing_migrating_desktop(config.clone()).is_err());
    assert!(!missing.exists());
    assert!(
        kinforge_storage::Database::open_existing_with_migration_guard(&missing, |_| {
            panic!("missing database must never enter the migration guard")
        })
        .is_err()
    );
    assert!(!missing.exists());
    let unrelated = f.0.join("unrelated.db");
    let conn = rusqlite::Connection::open(&unrelated).unwrap();
    conn.execute_batch(
        "CREATE TABLE unrelated(value TEXT); INSERT INTO unrelated VALUES('preserve');",
    )
    .unwrap();
    drop(conn);
    let before = std::fs::read(&unrelated).unwrap();
    let config = Config {
        database_path: unrelated.clone(),
        ..config
    };
    assert!(Application::open_existing_migrating_desktop(config).is_err());
    assert_eq!(std::fs::read(&unrelated).unwrap(), before);
}
