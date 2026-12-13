use kinforge_config::Config;
use kinforge_core::{
    calendar::CivilDate,
    models::{
        JurisdictionId, JurisdictionRecord, LocalityAssertion, LocalityAssertionId, LocalityValue,
        Place,
    },
};
use kinforge_storage::Database;
use std::{
    path::PathBuf,
    process::{Command, Output},
};

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        let path =
            std::env::temp_dir().join(format!("kf-cli-locality-{}", LocalityAssertionId::new()));
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_kinforge"))
            .arg("--config")
            .arg(self.0.join("config.toml"))
            .arg("--db")
            .arg(self.0.join("library.db"))
            .args(args)
            .output()
            .unwrap()
    }
    fn successful(&self, args: &[&str]) -> String {
        let output = self.run(args);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn cli_dated_locality_evidence_search_preserves_competing_and_unknown_records() {
    let f = Fixture::new();
    let path = f.0.join("library.db");
    Config {
        database_path: path.clone(),
        backup_on_open: false,
        backup_on_close: false,
        automatic_backup_minutes: 0,
        ..Default::default()
    }
    .save(f.0.join("config.toml"))
    .unwrap();
    let db = Database::open(&path).unwrap();
    let a = Place::new("Same recorded place");
    let b = Place::new("Same recorded place");
    db.insert_place(&a).unwrap();
    db.insert_place(&b).unwrap();
    let day = |s| CivilDate::parse_iso(s).unwrap();
    let from = day("1800-01-01");
    let to = day("1850-12-31");
    let alias = LocalityAssertion {
        id: LocalityAssertionId::new(),
        place_id: a.id.clone(),
        value: LocalityValue::Name {
            text: "Ancienne r\u{e9}gion".into(),
            language: Some("fr".into()),
        },
        from: Some(from),
        to: Some(to),
        provenance: "Synthetic register A".into(),
        notes: None,
    };
    let competing = LocalityAssertion {
        id: LocalityAssertionId::new(),
        provenance: "Synthetic register B".into(),
        ..alias.clone()
    };
    let possible = LocalityAssertion {
        id: LocalityAssertionId::new(),
        place_id: b.id.clone(),
        from: None,
        to: None,
        provenance: "Synthetic register C".into(),
        ..alias.clone()
    };
    let coordinate = LocalityAssertion {
        id: LocalityAssertionId::new(),
        value: LocalityValue::Coordinates {
            latitude: 48.,
            longitude: 7.,
            uncertainty_metres: Some(100.),
        },
        ..alias.clone()
    };
    for record in [&alias, &competing, &possible, &coordinate] {
        db.insert_locality_assertion(record).unwrap();
    }
    let jurisdiction = JurisdictionRecord {
        id: JurisdictionId::new(),
        place_id: a.id.clone(),
        from,
        to,
        category: "Civil".into(),
        name: "Ancienne r\u{e9}gion".into(),
        provenance: "Synthetic jurisdiction A".into(),
    };
    let rival = JurisdictionRecord {
        id: JurisdictionId::new(),
        provenance: "Synthetic jurisdiction B".into(),
        ..jurisdiction.clone()
    };
    db.insert_jurisdiction(&jurisdiction).unwrap();
    db.insert_jurisdiction(&rival).unwrap();
    let before_aliases = db.list_locality_assertions().unwrap();
    let before_jurisdictions = db.list_jurisdictions().unwrap();
    drop(db);
    let query = "ANCIENNE--R\u{c9}GION";
    let bounded = f.successful(&["place", "search-aliases", query, "--on", "1850-12-31"]);
    assert!(bounded.contains(&alias.id.as_str()));
    assert!(bounded.contains(&competing.id.as_str()));
    assert!(bounded.contains(&possible.id.as_str()));
    assert!(!bounded.contains(&coordinate.id.as_str()));
    assert_eq!(bounded.matches("Within recorded bounds").count(), 2);
    assert_eq!(
        bounded
            .matches("Possible; recorded bounds incomplete")
            .count(),
        1
    );
    let later = f.successful(&["place", "search-aliases", query, "--on", "1851-01-01"]);
    assert!(later.contains(&possible.id.as_str()));
    assert!(!later.contains(&alias.id.as_str()));
    assert!(!later.contains(&competing.id.as_str()));
    let jurisdictions =
        f.successful(&["place", "search-jurisdictions", query, "--on", "1800-01-01"]);
    assert!(jurisdictions.contains(&jurisdiction.id.as_str()));
    assert!(jurisdictions.contains(&rival.id.as_str()));
    assert_eq!(jurisdictions.matches("Within recorded bounds").count(), 2);
    assert!(f
        .successful(&["place", "search-jurisdictions", query, "--on", "1851-01-01"])
        .trim()
        .is_empty());
    assert!(f
        .successful(&["place", "search-aliases", "ancienne region"])
        .trim()
        .is_empty());
    for command in ["search-aliases", "search-jurisdictions"] {
        assert!(!f.run(&["place", command, "--", "---"]).status.success());
        assert!(!f
            .run(&["place", command, query, "--on", "1850-02-30"])
            .status
            .success());
    }
    let db = Database::open_existing_current(&path).unwrap();
    assert_eq!(db.list_locality_assertions().unwrap(), before_aliases);
    assert_eq!(db.list_jurisdictions().unwrap(), before_jurisdictions);
    assert_eq!(db.get_place(&a.id).unwrap(), a);
    assert_eq!(db.get_place(&b.id).unwrap(), b);
}
