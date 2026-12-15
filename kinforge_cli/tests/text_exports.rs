use kinforge_config::Config;
use kinforge_core::{
    calendar::CivilDate,
    models::{
        Citation, Event, EventDate, EventType, NameType, Person, PersonId, PersonName, Place, Sex,
        Source,
    },
};
use kinforge_storage::Database;
use std::{
    path::{Path, PathBuf},
    process::{Command, Output},
};

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("kf-text-exports-{}", PersonId::new()));
        std::fs::create_dir(&path).unwrap();
        let config = Config {
            database_path: path.join("library.db"),
            // Exports must not run even an enabled ordinary startup backup.
            backup_on_open: true,
            ..Default::default()
        };
        config.save(path.join("config.toml")).unwrap();
        Self(path)
    }

    fn run(&self, db: &Path, kind: &str, output: &Path) -> Output {
        Command::new(env!("CARGO_BIN_EXE_kinforge"))
            .arg("--config")
            .arg(self.0.join("config.toml"))
            .arg("--db")
            .arg(db)
            .args(["export", kind])
            .arg(output)
            .output()
            .unwrap()
    }

    fn success(&self, kind: &str) -> String {
        let dest = self.0.join(format!("{kind}.txt"));
        let result = self.run(&self.0.join("library.db"), kind, &dest);
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        std::fs::read_to_string(dest).unwrap()
    }

    fn no_partial_files(&self) {
        assert!(std::fs::read_dir(&self.0).unwrap().all(|entry| {
            !entry
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with(".kf-export-")
        }));
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn multiline_text_exports_are_complete_and_non_overwriting() {
    let f = Fixture::new();
    let path = f.0.join("library.db");
    let db = Database::open(&path).unwrap();
    let mut person = Person::new(Sex::Female);
    person.names.push(PersonName {
        given: Some("Anne\rMarie".into()),
        surname: Some("D,\u{e9}\"Test\nName".into()),
        name_type: NameType::Birth,
        prefix: None,
        suffix: None,
    });
    db.insert_person(&person).unwrap();
    let mut place = Place::new("Old\rTown, \"District\"");
    place.latitude = Some(48.);
    place.longitude = Some(7.);
    db.insert_place(&place).unwrap();
    let mut event = Event::new(EventType::Birth, person.id.clone());
    event.date = Some(EventDate::Exact(
        CivilDate::parse_iso("1837-12-10").unwrap(),
    ));
    event.place_id = Some(place.id.clone());
    db.insert_event(&event).unwrap();
    let mut source = Source::new("Register\rBook, \"A\"");
    source.author = Some("First\nLast".into());
    source.year = Some(1837);
    db.insert_source(&source).unwrap();
    let citation = Citation::new(source.id.clone(), event.id.clone());
    db.insert_citation(&citation).unwrap();
    drop(db);

    let people = f.success("csv");
    assert_eq!(people, format!(
        "id,given,surname,sex,birth_year,death_year\r\n{},\"Anne\rMarie\",\"D,\u{e9}\"\"Test\nName\",Female,1837,\r\n", person.id
    ));
    let events = f.success("events-csv");
    assert_eq!(events, format!(
        "person_id,person_name,event_type,date,place\r\n{},\"Anne\rMarie D,\u{e9}\"\"Test\nName\",Birth,10 Dec 1837,\"Old\rTown, \"\"District\"\"\"\r\n", person.id
    ));
    let sources = f.success("sources-csv");
    assert_eq!(sources, format!(
        "id,title,author,year,citation_count\r\n{},\"Register\rBook, \"\"A\"\"\",\"First\nLast\",1837,1\r\n", source.id
    ));
    assert!(f.success("markdown").contains("Old\rTown, \"District\""));
    for kind in ["csv", "events-csv", "sources-csv", "markdown"] {
        let dest = f.0.join(format!("{kind}.txt"));
        let before = std::fs::read(&dest).unwrap();
        assert!(!f.run(&path, kind, &dest).status.success());
        assert_eq!(std::fs::read(&dest).unwrap(), before);
    }
    let missing = f.0.join("missing.db");
    for kind in ["csv", "events-csv", "sources-csv", "markdown"] {
        let dest = f.0.join(format!("missing-{kind}.txt"));
        assert!(!f.run(&missing, kind, &dest).status.success());
        assert!(!dest.exists());
        assert!(!missing.exists());
    }
    f.no_partial_files();
    assert!(!f.0.join("backups").exists());
    let db = Database::open_existing_current(&path).unwrap();
    assert_eq!(db.get_person(&person.id).unwrap(), person);
    assert_eq!(db.get_event(&event.id).unwrap(), event);
    assert_eq!(db.get_source(&source.id).unwrap(), source);
    assert_eq!(
        db.list_citations_for_source(&source.id).unwrap(),
        vec![citation]
    );
}

#[test]
fn malformed_database_values_never_publish_a_partial_text_export() {
    let f = Fixture::new();
    let path = f.0.join("library.db");
    let db = Database::open(&path).unwrap();
    let valid = Person::new(Sex::Male);
    let corrupt = Person::new(Sex::Female);
    db.insert_person(&valid).unwrap();
    db.insert_person(&corrupt).unwrap();
    let a = Event::new(EventType::Birth, valid.id.clone());
    let b = Event::new(EventType::Birth, corrupt.id.clone());
    db.insert_event(&a).unwrap();
    db.insert_event(&b).unwrap();
    let source = Source::new("Synthetic source");
    db.insert_source(&source).unwrap();
    let citation = Citation::new(source.id.clone(), a.id.clone());
    db.insert_citation(&citation).unwrap();
    drop(db);
    // Deliberate corruption of isolated synthetic records only.
    let sql = rusqlite::Connection::open(&path).unwrap();
    sql.execute(
        "UPDATE events SET date_kind='invalid', date_value='invalid' WHERE id=?1",
        [b.id.as_str()],
    )
    .unwrap();
    sql.execute(
        "UPDATE citations SET confidence='invalid' WHERE id=?1",
        [citation.id.as_str()],
    )
    .unwrap();
    drop(sql);

    for kind in [
        "csv",
        "events-csv",
        "markdown",
        "sources-csv",
        "html",
        "json",
        "gedcom",
    ] {
        let dest = f.0.join(format!("{kind}.txt"));
        let result = f.run(&path, kind, &dest);
        assert!(
            !result.status.success(),
            "{kind} silently accepted corrupt records"
        );
        let error = String::from_utf8_lossy(&result.stderr);
        if kind == "sources-csv" {
            assert!(error.contains("confidence"), "{kind}: {error}");
        } else {
            assert!(error.contains("Invalid stored date"), "{kind}: {error}");
        }
        assert!(!dest.exists(), "{kind} published incomplete output");
    }
    f.no_partial_files();
}

#[test]
fn remaining_formats_preserve_records_and_refuse_missing_inputs() {
    let f = Fixture::new();
    let path = f.0.join("library.db");
    let db = Database::open(&path).unwrap();
    let mut person = Person::new(Sex::Female);
    person.names.push(PersonName {
        given: Some("?lise".into()),
        surname: Some("<Example>".into()),
        name_type: NameType::Birth,
        prefix: None,
        suffix: None,
    });
    db.insert_person(&person).unwrap();
    let mut place = Place::new("Old\\Town\r\n\"District\"");
    place.latitude = Some(48.0);
    place.longitude = Some(7.0);
    db.insert_place(&place).unwrap();
    db.insert_place(&Place::new("Unlocated")).unwrap();
    let mut event = Event::new(EventType::Birth, person.id.clone());
    event.place_id = Some(place.id.clone());
    event.date = Some(EventDate::Approximate(
        CivilDate::parse_iso("1837-12-10").unwrap(),
    ));
    db.insert_event(&event).unwrap();
    drop(db);
    let html = f.success("html");
    assert!(html.contains("?lise &lt;Example&gt;"));
    assert!(html.contains("about 10 Dec 1837"));
    let geo: serde_json::Value = serde_json::from_str(&f.success("geojson")).unwrap();
    assert_eq!(geo["features"].as_array().unwrap().len(), 1);
    assert_eq!(geo["features"][0]["properties"]["name"], place.name);
    assert_eq!(
        geo["features"][0]["geometry"]["coordinates"],
        serde_json::json!([7.0, 48.0])
    );
    let json: serde_json::Value = serde_json::from_str(&f.success("json")).unwrap();
    assert!(json["places"]
        .as_array()
        .unwrap()
        .iter()
        .any(|p| p["name"] == place.name));
    let ged = f.success("gedcom");
    assert!(ged.contains("0 HEAD") && ged.contains("0 TRLR"));
    let native = f.0.join("native.db");
    let result = f.run(&path, "native", &native);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let copy = Database::open_existing_read_only(&native).unwrap();
    assert_eq!(copy.get_event(&event.id).unwrap(), event);
    assert_eq!(copy.get_person(&person.id).unwrap(), person);
    assert_eq!(copy.get_place(&place.id).unwrap(), place);
    drop(copy);
    for kind in ["html", "geojson", "json", "gedcom", "native"] {
        let dest = if kind == "native" {
            native.clone()
        } else {
            f.0.join(format!("{kind}.txt"))
        };
        let before = std::fs::read(&dest).unwrap();
        assert!(!f.run(&path, kind, &dest).status.success());
        assert_eq!(std::fs::read(&dest).unwrap(), before);
        let missing = f.0.join("missing.db");
        let fresh = f.0.join(format!("missing-{kind}.db"));
        assert!(!f.run(&missing, kind, &fresh).status.success());
        assert!(!missing.exists() && !fresh.exists());
    }
    f.no_partial_files();
    assert!(!f.0.join("backups").exists());
    let sql = rusqlite::Connection::open(&path).unwrap();
    sql.execute(
        "UPDATE places SET latitude=91 WHERE id=?1",
        [place.id.as_str()],
    )
    .unwrap();
    drop(sql);
    let invalid = f.0.join("invalid.geojson");
    let result = f.run(&path, "geojson", &invalid);
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("Invalid coordinates"));
    assert!(!invalid.exists());
    f.no_partial_files();
}
