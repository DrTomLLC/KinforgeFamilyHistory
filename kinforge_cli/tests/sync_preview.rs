use kinforge_config::Config;
use kinforge_core::models::{Person, Sex};
use kinforge_storage::Database;
use kinforge_sync::{FileSyncBackend, SyncBackend};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "kf-cli-preview-{}",
            kinforge_core::models::PersonId::new()
        ));
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn run(&self, db: &Path, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_kinforge"))
            .arg("--config")
            .arg(self.0.join("config.toml"))
            .arg("--db")
            .arg(db)
            .args(args)
            .output()
            .unwrap()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn preview_existing_file_and_pull_exact_generation() {
    let f = Fixture::new();
    let source_path = f.0.join("source.db");
    let destination = f.0.join("destination.db");
    let config = Config {
        database_path: destination.clone(),
        backup_on_open: false,
        ..Config::default()
    };
    config.save(f.0.join("config.toml")).unwrap();
    let source = Database::open(&source_path).unwrap();
    let person = Person::new(Sex::Female);
    source.insert_person(&person).unwrap();
    let generation = FileSyncBackend::new(f.0.join("snapshots"))
        .push(&source)
        .unwrap()
        .snapshot_path
        .unwrap();
    let dest = Database::open(&destination).unwrap();
    let existing = Person::new(Sex::Male);
    dest.insert_person(&existing).unwrap();
    drop(dest);
    let path = generation.to_str().unwrap();
    let before = std::fs::read(&generation).unwrap();
    let destination_before = std::fs::read(&destination).unwrap();
    let preview = f.run(&destination, &["sync", "preview", path]);
    assert!(
        preview.status.success(),
        "{}",
        String::from_utf8_lossy(&preview.stderr)
    );
    let stdout = String::from_utf8_lossy(&preview.stdout);
    assert!(stdout.contains("Records to add: 1"));
    assert!(stdout.contains("Identical records to skip: 0"));
    assert_eq!(std::fs::read(&destination).unwrap(), destination_before);
    assert_eq!(
        Database::open_existing_current(&destination)
            .unwrap()
            .list_people()
            .unwrap(),
        vec![existing.clone()]
    );
    let missing = f.0.join("missing.db");
    assert!(!f.run(&missing, &["sync", "preview", path]).status.success());
    assert!(!missing.exists());
    let invalid = f.0.join("invalid.db");
    std::fs::write(&invalid, b"not a database").unwrap();
    assert!(!f.run(&invalid, &["sync", "preview", path]).status.success());
    assert_eq!(std::fs::read(&invalid).unwrap(), b"not a database");
    let pull = f.run(&destination, &["sync", "pull", path]);
    assert!(
        pull.status.success(),
        "{}",
        String::from_utf8_lossy(&pull.stderr)
    );
    let dest = Database::open_existing_current(&destination).unwrap();
    assert_eq!(dest.get_person(&person.id).unwrap(), person);
    assert_eq!(dest.get_person(&existing.id).unwrap(), existing);
    assert_eq!(dest.list_people().unwrap().len(), 2);
    drop(dest);
    let repeat = f.run(&destination, &["sync", "preview", path]);
    assert!(
        repeat.status.success(),
        "{}",
        String::from_utf8_lossy(&repeat.stderr)
    );
    assert!(String::from_utf8_lossy(&repeat.stdout).contains("Records to add: 0"));
    assert!(String::from_utf8_lossy(&repeat.stdout).contains("Identical records to skip: 1"));
    assert_eq!(std::fs::read(&generation).unwrap(), before);
}
