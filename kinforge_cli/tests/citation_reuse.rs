use kinforge_config::Config;
use kinforge_core::models::*;
use kinforge_storage::Database;
use std::{path::PathBuf, process::Command};

#[test]
fn cli_citation_reuse_requires_exact_records_and_explicit_confidence() {
    let dir = std::env::temp_dir().join(format!("kf-cli-reuse-{}", PersonId::new()));
    std::fs::create_dir(&dir).unwrap();
    struct Cleanup(PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let _cleanup = Cleanup(dir.clone());
    let path = dir.join("library.db");
    let config = dir.join("config.toml");
    Config {
        database_path: path.clone(),
        backup_on_open: false,
        backup_on_close: false,
        automatic_backup_minutes: 0,
        ..Default::default()
    }
    .save(&config)
    .unwrap();
    let db = Database::open(&path).unwrap();
    let p = Person::new(Sex::Unknown);
    let q = Person::new(Sex::Unknown);
    db.insert_person(&p).unwrap();
    db.insert_person(&q).unwrap();
    let from = Event::new(EventType::Census, p.id.clone());
    let to = Event::new(EventType::Residence, q.id.clone());
    db.insert_event(&from).unwrap();
    db.insert_event(&to).unwrap();
    let source = Source::new("Original census");
    db.insert_source(&source).unwrap();
    let mut original = Citation::new(source.id.clone(), from.id.clone());
    original.page = Some("Sheet 8B".into());
    original.notes = Some("Exact wording\n?lise".into());
    original.confidence = ConfidenceLevel::Direct;
    db.insert_citation(&original).unwrap();
    drop(db);
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_kinforge"))
            .arg("--config")
            .arg(&config)
            .arg("--db")
            .arg(&path)
            .args(["citation", "reuse"])
            .args(args)
            .output()
            .unwrap()
    };
    let id = original.id.to_string();
    let event = to.id.to_string();
    assert!(!run(&[&id, "--event", &event]).status.success());
    assert!(!run(&["", "--event", &event, "--confidence", "primary"])
        .status
        .success());
    assert!(!run(&[
        &id,
        "--event",
        &from.id.to_string(),
        "--confidence",
        "primary"
    ])
    .status
    .success());
    let args = [&id[..], "--event", &event[..], "--confidence", "primary"];
    let result = run(&args);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(!run(&args).status.success());
    let db = Database::open_existing_read_only(&path).unwrap();
    let copies = db.list_citations_for_event(&to.id).unwrap();
    assert_eq!(copies.len(), 1);
    assert_ne!(copies[0].id, original.id);
    assert_eq!(copies[0].source_id, original.source_id);
    assert_eq!(copies[0].page, original.page);
    assert_eq!(copies[0].notes, original.notes);
    assert_eq!(copies[0].confidence, ConfidenceLevel::Primary);
    assert_eq!(db.get_citation(&original.id).unwrap(), original);
}
