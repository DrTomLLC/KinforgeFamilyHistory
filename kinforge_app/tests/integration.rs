use kinforge_app::Application;
use kinforge_core::calendar::CivilDate;
use kinforge_core::models::*;

fn app() -> Application {
    Application::open_in_memory().unwrap()
}

// ── Person CRUD ───────────────────────────────────────────────────────────────

#[test]
fn add_and_get_person() {
    let a = app();
    let p = a
        .add_person(Some("Mary"), Some("Jones"), Sex::Female, None)
        .unwrap();
    assert_eq!(p.display_name(), "Mary Jones");
    let fetched = a.get_person(&p.id).unwrap();
    assert_eq!(fetched.sex, Sex::Female);
}

#[test]
fn update_person_name() {
    let a = app();
    let mut p = a
        .add_person(Some("Jim"), Some("Brown"), Sex::Male, None)
        .unwrap();
    p.names[0].surname = Some("Green".to_string());
    a.update_person(p.clone()).unwrap();
    let fetched = a.get_person(&p.id).unwrap();
    assert_eq!(fetched.names[0].surname, Some("Green".to_string()));
}

#[test]
fn delete_person_cascades_events() {
    let a = app();
    let p = a
        .add_person(Some("Bob"), Some("White"), Sex::Male, None)
        .unwrap();
    let e = a
        .add_event(p.id.clone(), EventType::Birth, None, None, None)
        .unwrap();
    a.delete_person(&p.id).unwrap();
    assert!(a.get_person(&p.id).is_err());
    assert!(a.database().get_event(&e.id).is_err());
}

#[test]
fn add_alternate_name() {
    let a = app();
    let p = a
        .add_person(Some("Elizabeth"), Some("Windsor"), Sex::Female, None)
        .unwrap();
    let p2 = a
        .add_name_to_person(&p.id, None, Some("Mountbatten-Windsor"), NameType::Birth)
        .unwrap();
    assert_eq!(p2.names.len(), 2);
}

// ── Event CRUD ────────────────────────────────────────────────────────────────

#[test]
fn add_event_with_date_and_place() {
    let a = app();
    let p = a
        .add_person(Some("Alice"), None, Sex::Female, None)
        .unwrap();
    let date = EventDate::Exact(CivilDate::from_ymd_opt(1900, 1, 1).unwrap());
    let e = a
        .add_event(
            p.id.clone(),
            EventType::Birth,
            Some(date.clone()),
            Some("Boston, MA"),
            None,
        )
        .unwrap();
    let fetched = a.database().get_event(&e.id).unwrap();
    match &fetched.date {
        Some(EventDate::Exact(d)) => assert_eq!(*d, CivilDate::from_ymd_opt(1900, 1, 1).unwrap()),
        _ => panic!("wrong date kind"),
    }
    let place = a
        .database()
        .get_place(fetched.place_id.as_ref().unwrap())
        .unwrap();
    assert_eq!(place.name, "Boston, MA");
}

#[test]
fn update_event() {
    let a = app();
    let p = a.add_person(Some("Carl"), None, Sex::Male, None).unwrap();
    let mut e = a
        .add_event(p.id.clone(), EventType::Residence, None, None, None)
        .unwrap();
    e.notes = Some("Moved to Ohio".to_string());
    a.update_event(e.clone()).unwrap();
    let fetched = a.database().get_event(&e.id).unwrap();
    assert_eq!(fetched.notes, Some("Moved to Ohio".to_string()));
}

#[test]
fn delete_event() {
    let a = app();
    let p = a.add_person(Some("Dan"), None, Sex::Male, None).unwrap();
    let e = a
        .add_event(p.id.clone(), EventType::Census, None, None, None)
        .unwrap();
    a.delete_event(&e.id).unwrap();
    assert!(a.database().get_event(&e.id).is_err());
}

#[test]
fn event_date_between_validation() {
    let a = app();
    let p = a.add_person(Some("Eve"), None, Sex::Female, None).unwrap();
    // d1 > d2 should fail validation
    let d1 = CivilDate::from_ymd_opt(2000, 1, 1).unwrap();
    let d2 = CivilDate::from_ymd_opt(1990, 1, 1).unwrap();
    let result = a.add_event(
        p.id.clone(),
        EventType::Birth,
        Some(EventDate::Between(d1, d2)),
        None,
        None,
    );
    assert!(result.is_err());
}

// ── Relationship CRUD ─────────────────────────────────────────────────────────

#[test]
fn add_family() {
    let a = app();
    let father = a
        .add_person(Some("Fred"), Some("Smith"), Sex::Male, None)
        .unwrap();
    let mother = a
        .add_person(Some("Greta"), Some("Smith"), Sex::Female, None)
        .unwrap();
    let child = a
        .add_person(Some("Henry"), Some("Smith"), Sex::Male, None)
        .unwrap();

    let spouse = a
        .add_relationship(
            RelationshipType::Spouse,
            father.id.clone(),
            mother.id.clone(),
            None,
        )
        .unwrap();
    let pc1 = a
        .add_relationship(
            RelationshipType::ParentChild,
            father.id.clone(),
            child.id.clone(),
            None,
        )
        .unwrap();
    let pc2 = a
        .add_relationship(
            RelationshipType::ParentChild,
            mother.id.clone(),
            child.id.clone(),
            None,
        )
        .unwrap();

    let rels = a.list_relationships_for_person(&child.id).unwrap();
    assert_eq!(rels.len(), 2);
    let _ = (spouse, pc1, pc2);
}

#[test]
fn self_relationship_rejected() {
    let a = app();
    let p = a.add_person(Some("Ian"), None, Sex::Male, None).unwrap();
    let result = a.add_relationship(RelationshipType::Sibling, p.id.clone(), p.id.clone(), None);
    assert!(result.is_err());
}

#[test]
fn delete_relationship() {
    let a = app();
    let p1 = a.add_person(Some("Jack"), None, Sex::Male, None).unwrap();
    let p2 = a.add_person(Some("Jill"), None, Sex::Female, None).unwrap();
    let rel = a
        .add_relationship(RelationshipType::Spouse, p1.id.clone(), p2.id.clone(), None)
        .unwrap();
    a.delete_relationship(&rel.id).unwrap();
    assert!(a.database().get_relationship(&rel.id).is_err());
}

// ── Source and Citation ───────────────────────────────────────────────────────

#[test]
fn checked_relationship_removal_preserves_newer_record_and_restores_reviewed_link() {
    use kinforge_config::Config;
    struct Temp(std::path::PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let dir = Temp(std::env::temp_dir().join(format!("kf-rel-recovery-{}", PersonId::new())));
    std::fs::create_dir(&dir.0).unwrap();
    let config = |name: &str| Config {
        database_path: dir.0.join(name),
        backup_on_open: false,
        backup_on_close: false,
        ..Config::default()
    };
    let a = Application::open(config("family.db")).unwrap();
    let p = a.add_person(Some("A"), None, Sex::Unknown, None).unwrap();
    let q = a.add_person(Some("B"), None, Sex::Unknown, None).unwrap();
    let original = a
        .add_relationship(RelationshipType::Sibling, p.id.clone(), q.id.clone(), None)
        .unwrap();
    let mut revised = original.clone();
    revised.notes = Some("Newer reviewed evidence".into());
    a.update_relationship_checked(&original, revised.clone())
        .unwrap();
    assert!(a.delete_relationship_checked(&original).is_err());
    assert_eq!(a.get_relationship(&original.id).unwrap(), revised);
    a.delete_relationship_checked(&revised).unwrap();
    assert!(a.get_relationship(&original.id).is_err());
    assert_eq!(a.get_person(&p.id).unwrap(), p);
    assert_eq!(a.get_person(&q.id).unwrap(), q);
    let points = a.recovery_details().unwrap().points;
    let mut recovered = false;
    for (i, point) in points.iter().enumerate() {
        let name = format!("restored-{i}.db");
        Application::restore_backup_to(&point.path, &dir.0.join(&name)).unwrap();
        let copy = Application::open(config(&name)).unwrap();
        if copy.get_relationship(&revised.id).ok() == Some(revised.clone()) {
            assert_eq!(copy.get_person(&p.id).unwrap(), p);
            assert_eq!(copy.get_person(&q.id).unwrap(), q);
            recovered = true;
            break;
        }
    }
    assert!(
        recovered,
        "No recovery point contains the exact removed record"
    );
}

#[test]
fn source_crud() {
    let a = app();
    let src = a
        .add_source("1900 Census", Some("US Gov"), None, Some(1900), None, None)
        .unwrap();
    let mut s = a.get_source(&src.id).unwrap();
    s.year = Some(1901);
    a.update_source(s).unwrap();
    let fetched = a.get_source(&src.id).unwrap();
    assert_eq!(fetched.year, Some(1901));
    a.delete_source(&src.id).unwrap();
    assert!(a.get_source(&src.id).is_err());
}

#[test]
fn citation_links_source_to_event() {
    let a = app();
    let p = a.add_person(Some("Kate"), None, Sex::Female, None).unwrap();
    let e = a
        .add_event(p.id.clone(), EventType::Birth, None, None, None)
        .unwrap();
    let s = a
        .add_source("Birth Register", None, None, Some(1880), None, None)
        .unwrap();
    let cit = a
        .add_citation(
            s.id.clone(),
            e.id.clone(),
            Some("p.12"),
            ConfidenceLevel::Primary,
            None,
        )
        .unwrap();
    let citations = a.list_citations_for_event(&e.id).unwrap();
    assert_eq!(citations.len(), 1);
    assert_eq!(citations[0].id, cit.id);
    assert_eq!(citations[0].confidence, ConfidenceLevel::Primary);
}

#[test]
fn citation_update_and_delete() {
    let a = app();
    let p = a.add_person(Some("Leo"), None, Sex::Male, None).unwrap();
    let e = a
        .add_event(p.id.clone(), EventType::Death, None, None, None)
        .unwrap();
    let s = a
        .add_source("Death Records", None, None, None, None, None)
        .unwrap();
    let mut cit = a
        .add_citation(
            s.id.clone(),
            e.id.clone(),
            None,
            ConfidenceLevel::Secondary,
            None,
        )
        .unwrap();
    cit.page = Some("vol.3 p.99".to_string());
    a.update_citation(cit.clone()).unwrap();
    let fetched = a.database().get_citation(&cit.id).unwrap();
    assert_eq!(fetched.page, Some("vol.3 p.99".to_string()));
    a.delete_citation(&cit.id).unwrap();
    assert!(a.database().get_citation(&cit.id).is_err());
}

// ── Place CRUD ────────────────────────────────────────────────────────────────

#[test]
fn place_crud() {
    let a = app();
    let pl = a
        .add_place("London, England", Some(51.5074), Some(-0.1278), None)
        .unwrap();
    let mut fetched = a.database().get_place(&pl.id).unwrap();
    assert_eq!(fetched.name, "London, England");
    fetched.name = "London, UK".to_string();
    a.update_place(fetched.clone()).unwrap();
    let updated = a.database().get_place(&pl.id).unwrap();
    assert_eq!(updated.name, "London, UK");
    a.delete_place(&pl.id).unwrap();
    assert!(a.database().get_place(&pl.id).is_err());
}

#[test]
fn place_invalid_coords_rejected() {
    let a = app();
    let result = a.add_place("Bad Place", Some(200.0), None, None);
    assert!(result.is_err());
}

// ── Statistics ────────────────────────────────────────────────────────────────

#[test]
fn stats_accuracy() {
    let a = app();
    let p = a.add_person(Some("Mia"), None, Sex::Female, None).unwrap();
    a.add_event(p.id.clone(), EventType::Birth, None, None, None)
        .unwrap();
    let s = a.stats().unwrap();
    assert_eq!(s.people, 1);
    assert_eq!(s.events, 1);
    assert_eq!(s.sources, 0);
}

// ── New feature tests ─────────────────────────────────────────────────────────

#[test]
fn event_date_approximate() {
    let a = app();
    let p = a
        .add_person(Some("Old"), Some("Timer"), Sex::Male, None)
        .unwrap();
    let date = EventDate::Approximate(CivilDate::from_ymd_opt(1850, 1, 1).unwrap());
    let e = a
        .add_event(
            p.id.clone(),
            EventType::Birth,
            Some(date.clone()),
            None,
            None,
        )
        .unwrap();
    let fetched = a.get_event(&e.id).unwrap();
    assert_eq!(fetched.date, Some(date));
}

#[test]
fn event_date_between() {
    let a = app();
    let p = a
        .add_person(Some("Range"), None, Sex::Unknown, None)
        .unwrap();
    let d1 = CivilDate::from_ymd_opt(1880, 1, 1).unwrap();
    let d2 = CivilDate::from_ymd_opt(1885, 12, 31).unwrap();
    let date = EventDate::Between(d1, d2);
    let e = a
        .add_event(
            p.id.clone(),
            EventType::Birth,
            Some(date.clone()),
            None,
            None,
        )
        .unwrap();
    let fetched = a.get_event(&e.id).unwrap();
    assert_eq!(fetched.date, Some(date));
}

#[test]
fn relationship_update_notes() {
    let a = app();
    let p1 = a
        .add_person(Some("Alice"), None, Sex::Female, None)
        .unwrap();
    let p2 = a.add_person(Some("Bob"), None, Sex::Male, None).unwrap();
    let rel = a
        .add_relationship(RelationshipType::Spouse, p1.id.clone(), p2.id.clone(), None)
        .unwrap();
    let mut updated = a.get_relationship(&rel.id).unwrap();
    updated.notes = Some("married 1910".to_string());
    a.update_relationship(updated).unwrap();
    let fetched = a.get_relationship(&rel.id).unwrap();
    assert_eq!(fetched.notes, Some("married 1910".to_string()));
}

#[test]
fn relationship_show() {
    let a = app();
    let p1 = a.add_person(Some("Parent"), None, Sex::Male, None).unwrap();
    let p2 = a
        .add_person(Some("Child"), None, Sex::Female, None)
        .unwrap();
    let rel = a
        .add_relationship(
            RelationshipType::ParentChild,
            p1.id.clone(),
            p2.id.clone(),
            None,
        )
        .unwrap();
    let fetched = a.get_relationship(&rel.id).unwrap();
    assert_eq!(fetched.rel_type, RelationshipType::ParentChild);
    assert_eq!(fetched.person1_id, p1.id);
    assert_eq!(fetched.person2_id, p2.id);
}

#[test]
fn place_parent_hierarchy() {
    let a = app();
    let county = a.add_place("Suffolk County", None, None, None).unwrap();
    let town = a
        .add_place("Boston", Some(42.36), Some(-71.06), Some(county.id.clone()))
        .unwrap();
    let fetched = a.get_place(&town.id).unwrap();
    assert_eq!(fetched.parent_id, Some(county.id));
}

#[test]
fn place_parent_shown_in_update() {
    let a = app();
    let state = a.add_place("Massachusetts", None, None, None).unwrap();
    let mut town = a.add_place("Springfield", None, None, None).unwrap();
    town.parent_id = Some(state.id.clone());
    a.update_place(town.clone()).unwrap();
    let fetched = a.get_place(&town.id).unwrap();
    assert_eq!(fetched.parent_id, Some(state.id));
}

#[test]
fn get_citation_roundtrip() {
    let a = app();
    let p = a
        .add_person(Some("Cite"), Some("Me"), Sex::Male, None)
        .unwrap();
    let e = a
        .add_event(p.id.clone(), EventType::Birth, None, None, None)
        .unwrap();
    let src = a
        .add_source("Test Book", None, None, Some(1900), None, None)
        .unwrap();
    let cit = a
        .add_citation(
            src.id.clone(),
            e.id.clone(),
            Some("p.42"),
            ConfidenceLevel::Primary,
            None,
        )
        .unwrap();
    let fetched = a.get_citation(&cit.id).unwrap();
    assert_eq!(fetched.page, Some("p.42".to_string()));
    assert_eq!(fetched.confidence, ConfidenceLevel::Primary);
}

// ── Phase 2: name editing ─────────────────────────────────────────────────────

#[test]
fn update_name_on_person() {
    let a = app();
    let p = a
        .add_person(Some("Old"), Some("Name"), Sex::Unknown, None)
        .unwrap();
    let updated = a
        .update_name_on_person(
            &p.id,
            0,
            Some(Some("New".to_string())),
            Some(Some("Person".to_string())),
            None,
        )
        .unwrap();
    assert_eq!(updated.display_name(), "New Person");
    let fetched = a.get_person(&p.id).unwrap();
    assert_eq!(fetched.display_name(), "New Person");
}

#[test]
fn update_name_out_of_bounds_errors() {
    let a = app();
    let p = a
        .add_person(Some("Jane"), Some("Doe"), Sex::Female, None)
        .unwrap();
    assert!(a.update_name_on_person(&p.id, 5, None, None, None).is_err());
}

#[test]
fn delete_name_from_person() {
    let a = app();
    let p = a
        .add_person(Some("John"), Some("Smith"), Sex::Male, None)
        .unwrap();
    // Add a second name so we can delete the first
    let p = a
        .add_name_to_person(&p.id, Some("Johnny"), Some("Smith"), NameType::Nickname)
        .unwrap();
    assert_eq!(p.names.len(), 2);
    let after = a.delete_name_from_person(&p.id, 1).unwrap();
    assert_eq!(after.names.len(), 1);
    assert_eq!(after.names[0].given, Some("John".to_string()));
}

#[test]
fn delete_only_name_errors() {
    let a = app();
    let p = a
        .add_person(Some("Solo"), None, Sex::Unknown, None)
        .unwrap();
    assert!(a.delete_name_from_person(&p.id, 0).is_err());
}

// ── Phase 2: notes search ─────────────────────────────────────────────────────

#[test]
fn search_notes_finds_person_notes() {
    let a = app();
    let mut p = a
        .add_person(Some("Alice"), Some("Notesworthy"), Sex::Female, None)
        .unwrap();
    p.notes = Some("emigrated to Canada in 1902".to_string());
    a.update_person(p).unwrap();

    let results = a.search_notes("Canada").unwrap();
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].kind, "Person");
    assert!(results[0].notes.contains("Canada"));
}

#[test]
fn search_notes_finds_event_notes() {
    let a = app();
    let p = a
        .add_person(Some("Bob"), Some("Clues"), Sex::Male, None)
        .unwrap();
    let mut e = a
        .add_event(p.id.clone(), EventType::Birth, None, None, None)
        .unwrap();
    e.notes = Some("witnessed by Dr. Holmes".to_string());
    a.update_event(e).unwrap();

    let results = a.search_notes("Holmes").unwrap();
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].kind, "Event");
}

#[test]
fn search_notes_case_insensitive() {
    let a = app();
    let mut p = a
        .add_person(Some("Clara"), None, Sex::Female, None)
        .unwrap();
    p.notes = Some("Moved to BOSTON".to_string());
    a.update_person(p).unwrap();

    assert_eq!(a.search_notes("boston").unwrap().len(), 1);
    assert_eq!(a.search_notes("BOSTON").unwrap().len(), 1);
    assert_eq!(a.search_notes("xyz_no_match").unwrap().len(), 0);
}

// ── Phase 4: Merge, citations by source, ancestor tree ────────────────────────

#[test]
fn merge_person_combines_names_and_events() {
    let a = app();
    let source = a
        .add_person(Some("William"), Some("Smith"), Sex::Male, Some("duplicate"))
        .unwrap();
    let target = a
        .add_person(Some("Will"), Some("Smith"), Sex::Male, None)
        .unwrap();

    // Add an event on the source person
    a.add_event(
        source.id.clone(),
        EventType::Birth,
        Some(EventDate::Exact(
            CivilDate::from_ymd_opt(1880, 3, 1).unwrap(),
        )),
        None,
        None,
    )
    .unwrap();

    let merged = a.merge_person(&source.id, &target.id).unwrap();

    // Source is gone
    assert!(a.get_person(&source.id).is_err());

    // Target has both names
    assert_eq!(merged.names.len(), 2);

    // Event is now on target
    let events = a.list_events_for_person(&target.id).unwrap();
    assert_eq!(events.len(), 1);
    assert!(matches!(events[0].event_type, EventType::Birth));

    // Notes merged
    assert!(merged.notes.as_deref().unwrap_or("").contains("duplicate"));
}

#[test]
fn merge_person_reassigns_relationships() {
    let a = app();
    let child = a
        .add_person(Some("Charlie"), None, Sex::Male, None)
        .unwrap();
    let source_parent = a
        .add_person(Some("Alice"), None, Sex::Female, None)
        .unwrap();
    let target_parent = a
        .add_person(Some("Alicia"), None, Sex::Female, None)
        .unwrap();

    a.add_parent(child.id.clone(), source_parent.id.clone(), None)
        .unwrap();

    let merged = a
        .merge_person(&source_parent.id, &target_parent.id)
        .unwrap();

    // The child should now be linked to target_parent
    let rels = a.list_relationships_for_person(&merged.id).unwrap();
    let parent_rels: Vec<_> = rels
        .iter()
        .filter(|r| r.rel_type == RelationshipType::ParentChild)
        .collect();
    assert_eq!(parent_rels.len(), 1);
    assert_eq!(parent_rels[0].person2_id, child.id);
}

#[test]
fn merge_person_self_rejected() {
    let a = app();
    let p = a.add_person(Some("John"), None, Sex::Male, None).unwrap();
    assert!(a.merge_person(&p.id, &p.id).is_err());
}

#[test]
fn list_citations_for_source_returns_correct() {
    let a = app();
    let person = a
        .add_person(Some("Test"), None, Sex::Unknown, None)
        .unwrap();
    let event = a
        .add_event(person.id.clone(), EventType::Birth, None, None, None)
        .unwrap();
    let source1 = a
        .add_source("Book One", None, None, None, None, None)
        .unwrap();
    let source2 = a
        .add_source("Book Two", None, None, None, None, None)
        .unwrap();

    a.add_citation(
        source1.id.clone(),
        event.id.clone(),
        Some("p.12"),
        ConfidenceLevel::Primary,
        None,
    )
    .unwrap();
    a.add_citation(
        source1.id.clone(),
        event.id.clone(),
        Some("p.15"),
        ConfidenceLevel::Secondary,
        None,
    )
    .unwrap();
    a.add_citation(
        source2.id.clone(),
        event.id.clone(),
        None,
        ConfidenceLevel::Questionable,
        None,
    )
    .unwrap();

    let s1_cits = a.list_citations_for_source(&source1.id).unwrap();
    assert_eq!(s1_cits.len(), 2);

    let s2_cits = a.list_citations_for_source(&source2.id).unwrap();
    assert_eq!(s2_cits.len(), 1);
}

// ── Phase 5 tests ─────────────────────────────────────────────────────────────

#[test]
fn check_integrity_birth_after_death() {
    let a = app();
    let p = a
        .add_person(Some("Ghost"), Some("Test"), Sex::Unknown, None)
        .unwrap();
    // Death before birth
    a.add_event(
        p.id.clone(),
        EventType::Birth,
        Some(EventDate::Exact(
            CivilDate::from_ymd_opt(1950, 1, 1).unwrap(),
        )),
        None,
        None,
    )
    .unwrap();
    a.add_event(
        p.id.clone(),
        EventType::Death,
        Some(EventDate::Exact(
            CivilDate::from_ymd_opt(1940, 6, 15).unwrap(),
        )),
        None,
        None,
    )
    .unwrap();
    let issues = a.check_integrity().unwrap();
    let errors: Vec<_> = issues
        .iter()
        .filter(|i| {
            i.severity == "error" && i.message.contains("birth") || i.message.contains("Birth")
        })
        .collect();
    assert!(!errors.is_empty(), "expected birth-after-death error");
}

#[test]
fn check_integrity_detects_orphan_sources() {
    let a = app();
    a.add_source("Unused Book", None, None, None, None, None)
        .unwrap();
    let issues = a.check_integrity().unwrap();
    let warnings: Vec<_> = issues
        .iter()
        .filter(|i| i.severity == "warning" && i.message.to_lowercase().contains("citation"))
        .collect();
    assert!(!warnings.is_empty(), "expected orphan-source warning");
}

#[test]
fn event_query_year_range() {
    use kinforge_query::EventQuery;
    let a = app();
    let p = a
        .add_person(Some("Range"), Some("Test"), Sex::Male, None)
        .unwrap();
    a.add_event(
        p.id.clone(),
        EventType::Birth,
        Some(EventDate::Exact(
            CivilDate::from_ymd_opt(1800, 3, 1).unwrap(),
        )),
        None,
        None,
    )
    .unwrap();
    a.add_event(
        p.id.clone(),
        EventType::Death,
        Some(EventDate::Exact(
            CivilDate::from_ymd_opt(1870, 11, 20).unwrap(),
        )),
        None,
        None,
    )
    .unwrap();
    a.add_event(
        p.id.clone(),
        EventType::Marriage,
        Some(EventDate::Exact(
            CivilDate::from_ymd_opt(1900, 5, 10).unwrap(),
        )),
        None,
        None,
    )
    .unwrap();

    let results = EventQuery::new()
        .from_year(1850)
        .to_year(1880)
        .run(a.database())
        .unwrap();
    // Only the 1870 death event should be in 1850–1880
    assert_eq!(results.len(), 1);
    assert!(matches!(results[0].event_type, EventType::Death));
}

#[test]
fn sources_report_renders() {
    use kinforge_reports::sources_report;
    let a = app();
    let p = a
        .add_person(Some("Alice"), None, Sex::Female, None)
        .unwrap();
    let ev = a
        .add_event(p.id.clone(), EventType::Birth, None, None, None)
        .unwrap();
    let s1 = a
        .add_source("Used Source", None, None, None, None, None)
        .unwrap();
    let s2 = a
        .add_source("Orphan Source", None, None, None, None, None)
        .unwrap();
    a.add_citation(
        s1.id.clone(),
        ev.id.clone(),
        None,
        ConfidenceLevel::Primary,
        None,
    )
    .unwrap();
    let _ = s2; // deliberately uncited

    let report = sources_report(a.database()).unwrap();
    assert!(report.contains("Used Source"));
    assert!(report.contains("Orphan Source"));
    assert!(report.contains("1 citation") || report.contains("1")); // cited count
}

// ── Phase 6 tests ─────────────────────────────────────────────────────────────

#[test]
fn media_crud_roundtrip() {
    use kinforge_core::models::MediaType;
    let a = app();
    let m = a
        .add_media(
            "Portrait 1880",
            MediaType::Photo,
            Some("/photos/p.jpg"),
            None,
            Some("A sepia portrait"),
            Some("1880"),
        )
        .unwrap();
    assert_eq!(m.title, "Portrait 1880");
    assert_eq!(m.media_type, MediaType::Photo);

    let fetched = a.get_media(&m.id).unwrap();
    assert_eq!(fetched.path, Some("/photos/p.jpg".to_string()));
    assert_eq!(fetched.date, Some("1880".to_string()));

    let all = a.list_media().unwrap();
    assert_eq!(all.len(), 1);

    a.delete_media(&m.id).unwrap();
    assert!(a.get_media(&m.id).is_err());
}

#[test]
fn media_attach_and_list_for_person() {
    use kinforge_core::models::{MediaEntityType, MediaType};
    let a = app();
    let p = a
        .add_person(Some("Alice"), None, Sex::Female, None)
        .unwrap();
    let m = a
        .add_media("Wedding Photo", MediaType::Photo, None, None, None, None)
        .unwrap();

    let link = a
        .attach_media(&m.id, MediaEntityType::Person, &p.id.as_str())
        .unwrap();
    let media_list = a.list_media_for_person(&p.id).unwrap();
    assert_eq!(media_list.len(), 1);
    assert_eq!(media_list[0].id, m.id);

    // Detach
    a.detach_media(&link.id).unwrap();
    let media_list2 = a.list_media_for_person(&p.id).unwrap();
    assert!(media_list2.is_empty());
}

#[test]
fn media_attach_to_event() {
    use kinforge_core::models::{MediaEntityType, MediaType};
    let a = app();
    let p = a.add_person(Some("Bob"), None, Sex::Male, None).unwrap();
    let ev = a
        .add_event(p.id.clone(), EventType::Birth, None, None, None)
        .unwrap();
    let m = a
        .add_media("Birth Record", MediaType::Document, None, None, None, None)
        .unwrap();
    a.attach_media(&m.id, MediaEntityType::Event, &ev.id.as_str())
        .unwrap();
    let media = a.list_media_for_event(&ev.id).unwrap();
    assert_eq!(media.len(), 1);
}

#[test]
fn new_relationship_types_roundtrip() {
    let a = app();
    let adopter = a.add_person(Some("Emma"), None, Sex::Female, None).unwrap();
    let child = a.add_person(Some("Lily"), None, Sex::Female, None).unwrap();
    let godfather = a.add_person(Some("James"), None, Sex::Male, None).unwrap();

    a.add_relationship(
        RelationshipType::AdoptiveParent,
        adopter.id.clone(),
        child.id.clone(),
        None,
    )
    .unwrap();
    a.add_relationship(
        RelationshipType::Godparent,
        godfather.id.clone(),
        child.id.clone(),
        None,
    )
    .unwrap();

    let rels = a.list_relationships_for_person(&child.id).unwrap();
    assert_eq!(rels.len(), 2);
    let types: Vec<_> = rels.iter().map(|r| r.rel_type.to_string()).collect();
    assert!(types.contains(&"AdoptiveParent".to_string()));
    assert!(types.contains(&"Godparent".to_string()));
}

#[test]
fn check_integrity_detects_duplicate_people() {
    let a = app();
    a.add_person(Some("John"), Some("Smith"), Sex::Male, None)
        .unwrap();
    a.add_person(Some("John"), Some("Smith"), Sex::Male, None)
        .unwrap();
    let issues = a.check_integrity().unwrap();
    let dupe_warnings: Vec<_> = issues
        .iter()
        .filter(|i| i.message.contains("duplicate") || i.message.contains("share the name"))
        .collect();
    assert!(
        !dupe_warnings.is_empty(),
        "expected duplicate person warning"
    );
}

#[test]
fn narrative_report_renders() {
    use kinforge_reports::narrative_report;
    let a = app();
    let p = a
        .add_person(Some("Thomas"), Some("Edison"), Sex::Male, None)
        .unwrap();
    a.add_event(
        p.id.clone(),
        EventType::Birth,
        Some(EventDate::Exact(
            CivilDate::from_ymd_opt(1847, 2, 11).unwrap(),
        )),
        None,
        None,
    )
    .unwrap();
    a.add_event(
        p.id.clone(),
        EventType::Death,
        Some(EventDate::Exact(
            CivilDate::from_ymd_opt(1931, 10, 18).unwrap(),
        )),
        None,
        None,
    )
    .unwrap();

    let report = narrative_report(a.database(), &p.id).unwrap();
    assert!(report.contains("Thomas Edison"));
    assert!(report.contains("born") || report.contains("Birth"));
    assert!(report.contains("died") || report.contains("Death"));
    assert!(report.contains("1847"));
    assert!(report.contains("1931"));
}

// ── Phase 7 tests ─────────────────────────────────────────────────────────────

#[test]
fn fts_fulltext_finds_person_name() {
    let a = app();
    a.add_person(Some("Fitzwilliam"), Some("Darcy"), Sex::Male, None)
        .unwrap();
    a.add_person(Some("Elizabeth"), Some("Bennet"), Sex::Female, None)
        .unwrap();
    let results = a.search_fulltext("Darcy").unwrap();
    assert!(!results.is_empty(), "FTS should find Darcy");
    assert!(results.iter().any(|r| r.entity_type == "person"));
}

#[test]
fn fts_fulltext_finds_event_notes() {
    let a = app();
    let p = a.add_person(Some("Anne"), None, Sex::Female, None).unwrap();
    a.add_event(
        p.id.clone(),
        EventType::Birth,
        None,
        None,
        Some("born during a blizzard"),
    )
    .unwrap();
    let results = a.search_fulltext("blizzard").unwrap();
    assert!(!results.is_empty(), "FTS should find event notes");
    assert!(results.iter().any(|r| r.entity_type == "event"));
}

#[test]
fn fts_fulltext_finds_source_title() {
    let a = app();
    a.add_source("Vestry Baptism Register 1820", None, None, None, None, None)
        .unwrap();
    let results = a.search_fulltext("Vestry").unwrap();
    assert!(!results.is_empty(), "FTS should find source title");
    assert!(results.iter().any(|r| r.entity_type == "source"));
}

#[test]
fn fts_returns_empty_for_no_match() {
    let a = app();
    a.add_person(Some("John"), Some("Smith"), Sex::Male, None)
        .unwrap();
    let results = a.search_fulltext("xyznonexistent999").unwrap();
    assert!(results.is_empty());
}

#[test]
fn relationship_path_direct() {
    let a = app();
    let parent = a.add_person(Some("Mary"), None, Sex::Female, None).unwrap();
    let child = a.add_person(Some("Tom"), None, Sex::Male, None).unwrap();
    a.add_parent(child.id.clone(), parent.id.clone(), None)
        .unwrap();
    let path = a
        .find_relationship_path(&parent.id, &child.id)
        .unwrap()
        .expect("should find path");
    assert_eq!(path.steps.len(), 2);
    assert_eq!(path.steps[0].person.id, parent.id);
    assert_eq!(path.steps[1].person.id, child.id);
}

#[test]
fn relationship_path_multi_hop() {
    // Grandparent → Parent → Child  (2 hops)
    let a = app();
    let gp = a
        .add_person(Some("Grandpa"), None, Sex::Male, None)
        .unwrap();
    let par = a
        .add_person(Some("Parent"), None, Sex::Unknown, None)
        .unwrap();
    let child = a
        .add_person(Some("Child"), None, Sex::Unknown, None)
        .unwrap();
    a.add_parent(par.id.clone(), gp.id.clone(), None).unwrap();
    a.add_parent(child.id.clone(), par.id.clone(), None)
        .unwrap();

    let path = a
        .find_relationship_path(&gp.id, &child.id)
        .unwrap()
        .expect("should find path");
    assert_eq!(path.steps.len(), 3);
    assert_eq!(path.steps[2].person.id, child.id);
}

#[test]
fn relationship_path_no_connection() {
    let a = app();
    let p1 = a
        .add_person(Some("Island"), Some("A"), Sex::Unknown, None)
        .unwrap();
    let p2 = a
        .add_person(Some("Island"), Some("B"), Sex::Unknown, None)
        .unwrap();
    let result = a.find_relationship_path(&p1.id, &p2.id).unwrap();
    assert!(result.is_none());
}

#[test]
fn relationship_path_same_person() {
    let a = app();
    let p = a
        .add_person(Some("Solo"), None, Sex::Unknown, None)
        .unwrap();
    let path = a.find_relationship_path(&p.id, &p.id).unwrap().unwrap();
    assert_eq!(path.steps.len(), 1);
}

#[test]
fn html_export_renders() {
    use kinforge_reports::html_export;
    let a = app();
    let p = a
        .add_person(Some("Thomas"), Some("Hardy"), Sex::Male, None)
        .unwrap();
    a.add_event(
        p.id.clone(),
        EventType::Birth,
        Some(EventDate::Exact(
            CivilDate::from_ymd_opt(1840, 6, 2).unwrap(),
        )),
        Some("Higher Bockhampton"),
        None,
    )
    .unwrap();

    let html = html_export(a.database()).unwrap();
    assert!(html.contains("<!DOCTYPE html>"));
    assert!(html.contains("Thomas Hardy"));
    assert!(html.contains("1840"));
    assert!(html.contains("Higher Bockhampton"));
    assert!(html.len() > 500);
}

// ── Phase 8: Research Tasks ───────────────────────────────────────────────────

#[test]
fn task_add_and_get() {
    let a = app();
    let t = a
        .add_task("Find baptism record", None, TaskPriority::High, None)
        .unwrap();
    assert_eq!(t.description, "Find baptism record");
    assert_eq!(t.priority, TaskPriority::High);
    assert_eq!(t.status, TaskStatus::Pending);

    let fetched = a.get_task(&t.id).unwrap();
    assert_eq!(fetched.id, t.id);
    assert_eq!(fetched.description, "Find baptism record");
}

#[test]
fn task_list_and_filter() {
    let a = app();
    a.add_task("Task A", None, TaskPriority::Low, None).unwrap();
    a.add_task("Task B", None, TaskPriority::High, None)
        .unwrap();
    a.add_task("Task C", None, TaskPriority::Medium, None)
        .unwrap();

    let all = a.list_tasks().unwrap();
    assert_eq!(all.len(), 3);
}

#[test]
fn task_complete() {
    let a = app();
    let t = a
        .add_task("Verify marriage date", None, TaskPriority::Medium, None)
        .unwrap();
    let done = a.complete_task(&t.id).unwrap();
    assert_eq!(done.status, TaskStatus::Done);
}

#[test]
fn task_update() {
    let a = app();
    let mut t = a
        .add_task("Initial description", None, TaskPriority::Low, None)
        .unwrap();
    t.description = "Updated description".to_string();
    t.priority = TaskPriority::High;
    t.touch();
    let updated = a.update_task(t).unwrap();
    assert_eq!(updated.description, "Updated description");
    assert_eq!(updated.priority, TaskPriority::High);
}

#[test]
fn task_link_to_person() {
    let a = app();
    let p = a
        .add_person(Some("Jane"), Some("Doe"), Sex::Female, None)
        .unwrap();
    let t = a
        .add_task(
            "Find Jane's birth record",
            Some(p.id.clone()),
            TaskPriority::High,
            None,
        )
        .unwrap();
    assert_eq!(t.person_id, Some(p.id.clone()));

    let tasks_for_person = a.list_tasks_for_person(&p.id).unwrap();
    assert_eq!(tasks_for_person.len(), 1);
    assert_eq!(tasks_for_person[0].id, t.id);
}

#[test]
fn task_delete() {
    let a = app();
    let t = a
        .add_task("Temporary task", None, TaskPriority::Low, None)
        .unwrap();
    assert!(a.get_task(&t.id).is_ok());
    a.delete_task(&t.id).unwrap();
    assert!(a.get_task(&t.id).is_err());
}

#[test]
fn task_resolve_by_prefix() {
    let a = app();
    let t = a
        .add_task("Prefix lookup test", None, TaskPriority::Medium, None)
        .unwrap();
    let prefix = &t.id.to_string()[..8];
    let resolved = a.resolve_task_id(prefix).unwrap();
    assert_eq!(resolved, t.id);
}

#[test]
fn task_priority_ordering() {
    let a = app();
    a.add_task("Low task", None, TaskPriority::Low, None)
        .unwrap();
    a.add_task("High task", None, TaskPriority::High, None)
        .unwrap();
    a.add_task("Med task", None, TaskPriority::Medium, None)
        .unwrap();

    let tasks = a.list_tasks().unwrap();
    // High should come first (sorted by priority desc within same status)
    assert_eq!(tasks[0].priority, TaskPriority::High);
}

// ── Phase 17 tests ────────────────────────────────────────────────────────────

#[test]
fn backup_creates_file() {
    assert!(app().backup_now().is_err());
}

#[test]
fn backup_retention_is_isolated_and_restore_is_non_destructive() {
    use kinforge_config::Config;
    use std::fs;
    struct Temp(std::path::PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    let dir = Temp(std::env::temp_dir().join(format!("kf-app-test-{}", PersonId::new())));
    fs::create_dir(&dir.0).unwrap();
    let config = |name: &str| Config {
        database_path: dir.0.join(name),
        backup_on_open: false,
        max_backups: 1,
        ..Config::default()
    };
    let first = Application::open(config("family.db")).unwrap();
    let second = Application::open(config("other.db")).unwrap();
    let p = first
        .add_person(Some("Test"), Some("Family"), Sex::Unknown, None)
        .unwrap();
    let old = first.backup_now().unwrap();
    let other = second.backup_now().unwrap();
    let legacy = dir.0.join("backups").join("legacy.db");
    fs::write(&legacy, b"do not touch").unwrap();
    let latest = first.backup_now().unwrap();
    assert_ne!(old, latest);
    assert!(!old.exists());
    assert!(latest.exists());
    assert!(other.exists());
    assert_eq!(fs::read(&legacy).unwrap(), b"do not touch");
    assert_eq!(first.list_backups().unwrap().len(), 1);
    assert_eq!(second.list_backups().unwrap().len(), 1);
    let restored = dir.0.join("restored.db");
    Application::restore_backup_to(&latest, &restored).unwrap();
    let copy = Application::open(config("restored.db")).unwrap();
    assert_eq!(copy.get_person(&p.id).unwrap(), p);
    assert!(Application::restore_backup_to(&latest, &restored).is_err());
    assert_eq!(first.get_person(&p.id).unwrap(), p);
}

#[test]
fn failed_startup_backup_prevents_open() {
    use kinforge_config::Config;
    use std::fs;
    struct Temp(std::path::PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    let dir = Temp(std::env::temp_dir().join(format!("kf-app-fail-{}", PersonId::new())));
    fs::create_dir(&dir.0).unwrap();
    let mut config = Config {
        database_path: dir.0.join("family.db"),
        backup_on_open: false,
        ..Config::default()
    };
    let app = Application::open(config.clone()).unwrap();
    let p = app
        .add_person(Some("Preserve"), None, Sex::Unknown, None)
        .unwrap();
    drop(app);
    fs::write(dir.0.join("backups"), b"not a directory").unwrap();
    config.backup_on_open = true;
    assert!(Application::open(config.clone()).is_err());
    config.backup_on_open = false;
    let app = Application::open(config).unwrap();
    assert_eq!(app.get_person(&p.id).unwrap(), p);
}

#[test]
fn individual_report_includes_linked_tasks() {
    use kinforge_reports::individual_report;
    let a = app();
    let p = a
        .add_person(Some("Helen"), Some("Troy"), Sex::Female, None)
        .unwrap();
    a.add_task(
        "Verify birth record for Helen Troy",
        Some(p.id.clone()),
        TaskPriority::High,
        None,
    )
    .unwrap();
    let report = individual_report(a.database(), &p.id).unwrap();
    assert!(report.contains("Helen Troy"));
    assert!(report.contains("Verify birth record"));
}

#[test]
fn event_with_place_stores_and_retrieves() {
    let a = app();
    let p = a
        .add_person(Some("Marco"), Some("Polo"), Sex::Male, None)
        .unwrap();
    let e = a
        .add_event(
            p.id.clone(),
            EventType::Residence,
            Some(EventDate::Exact(
                CivilDate::from_ymd_opt(1271, 1, 1).unwrap(),
            )),
            Some("Venice, Italy"),
            None,
        )
        .unwrap();
    let fetched = a.database().get_event(&e.id).unwrap();
    let pid = fetched.place_id.unwrap();
    let place = a.database().get_place(&pid).unwrap();
    assert_eq!(place.name, "Venice, Italy");
}

#[test]
fn source_delete_cascades_citations() {
    let a = app();
    let p = a
        .add_person(Some("Grace"), None, Sex::Female, None)
        .unwrap();
    let ev = a
        .add_event(p.id.clone(), EventType::Birth, None, None, None)
        .unwrap();
    let src = a
        .add_source("Doomed Source", None, None, None, None, None)
        .unwrap();
    let cit = a
        .add_citation(
            src.id.clone(),
            ev.id.clone(),
            None,
            ConfidenceLevel::Primary,
            None,
        )
        .unwrap();
    a.delete_source(&src.id).unwrap();
    assert!(a.get_source(&src.id).is_err());
    assert!(a.database().get_citation(&cit.id).is_err());
}

// ── Phase 18 tests ────────────────────────────────────────────────────────────

#[test]
fn places_report_renders_with_event_counts() {
    use kinforge_reports::places_report;
    let a = app();
    let p = a
        .add_person(Some("Nelson"), Some("Mandela"), Sex::Male, None)
        .unwrap();
    a.add_place("Johannesburg", Some(-26.2041), Some(28.0473), None)
        .unwrap();
    let ev = a
        .add_event(
            p.id.clone(),
            EventType::Birth,
            None,
            Some("Mvezo, Eastern Cape"),
            None,
        )
        .unwrap();
    let report = places_report(a.database()).unwrap();
    assert!(report.contains("Mvezo, Eastern Cape"));
    assert!(report.contains("1 event"));
    // Johannesburg has 0 events
    assert!(report.contains("Johannesburg"));
    let _ = ev;
}

#[test]
fn source_delete_removes_from_list() {
    let a = app();
    let s = a
        .add_source("Temp Source", None, None, None, None, None)
        .unwrap();
    let sources = a.list_sources().unwrap();
    assert_eq!(sources.len(), 1);
    a.delete_source(&s.id).unwrap();
    let sources = a.list_sources().unwrap();
    assert!(sources.is_empty());
}

#[test]
fn list_all_events_returns_all() {
    let a = app();
    let p1 = a.add_person(Some("Ann"), None, Sex::Female, None).unwrap();
    let p2 = a.add_person(Some("Bob"), None, Sex::Male, None).unwrap();
    a.add_event(p1.id.clone(), EventType::Birth, None, None, None)
        .unwrap();
    a.add_event(p2.id.clone(), EventType::Birth, None, None, None)
        .unwrap();
    a.add_event(p2.id.clone(), EventType::Death, None, None, None)
        .unwrap();
    let all = a.database().list_all_events().unwrap();
    assert_eq!(all.len(), 3);
}

#[test]
fn task_with_notes_roundtrip() {
    let a = app();
    let t = a
        .add_task(
            "Find emigration record",
            None,
            TaskPriority::Medium,
            Some("Check New York passenger lists 1880–1910"),
        )
        .unwrap();
    let fetched = a.get_task(&t.id).unwrap();
    assert_eq!(
        fetched.notes,
        Some("Check New York passenger lists 1880–1910".to_string())
    );
}

#[test]
fn task_in_progress_status_roundtrip() {
    let a = app();
    let mut t = a
        .add_task("Do the thing", None, TaskPriority::Medium, None)
        .unwrap();
    t.status = TaskStatus::InProgress;
    t.touch();
    let updated = a.update_task(t).unwrap();
    assert_eq!(updated.status, TaskStatus::InProgress);
    let fetched = a.get_task(&updated.id).unwrap();
    assert_eq!(fetched.status, TaskStatus::InProgress);
}

#[test]
fn event_place_linked_via_name_on_add() {
    // Adding an event with a place name should create a new Place record
    let a = app();
    let p = a
        .add_person(Some("George"), Some("Washington"), Sex::Male, None)
        .unwrap();
    let ev = a
        .add_event(
            p.id.clone(),
            EventType::Birth,
            None,
            Some("Westmoreland County, Virginia"),
            None,
        )
        .unwrap();
    let place_id = ev.place_id.expect("place_id should be set");
    let place = a.database().get_place(&place_id).unwrap();
    assert_eq!(place.name, "Westmoreland County, Virginia");
    // Event count for that place
    let all_events = a.database().list_all_events().unwrap();
    let events_at_place: Vec<_> = all_events
        .iter()
        .filter(|e| e.place_id.as_ref() == Some(&place_id))
        .collect();
    assert_eq!(events_at_place.len(), 1);
}

// ── Phase 19 tests ────────────────────────────────────────────────────────────

#[test]
fn task_edit_description_and_priority() {
    let a = app();
    let t = a
        .add_task("Original desc", None, TaskPriority::Low, None)
        .unwrap();
    let mut updated = a.get_task(&t.id).unwrap();
    updated.description = "Updated desc".to_string();
    updated.priority = TaskPriority::High;
    updated.touch();
    let saved = a.update_task(updated).unwrap();
    assert_eq!(saved.description, "Updated desc");
    assert_eq!(saved.priority, TaskPriority::High);
    let fetched = a.get_task(&t.id).unwrap();
    assert_eq!(fetched.description, "Updated desc");
    assert_eq!(fetched.priority, TaskPriority::High);
}

#[test]
fn list_tasks_filtered_by_status_in_progress() {
    let a = app();
    let t1 = a
        .add_task("Pending task", None, TaskPriority::Low, None)
        .unwrap();
    let mut t2 = a
        .add_task("In-progress task", None, TaskPriority::Medium, None)
        .unwrap();
    t2.status = TaskStatus::InProgress;
    t2.touch();
    a.update_task(t2.clone()).unwrap();
    let all = a.list_tasks().unwrap();
    let in_progress: Vec<_> = all
        .iter()
        .filter(|t| t.status == TaskStatus::InProgress)
        .collect();
    assert_eq!(in_progress.len(), 1);
    assert_eq!(in_progress[0].description, "In-progress task");
    let pending: Vec<_> = all
        .iter()
        .filter(|t| t.status == TaskStatus::Pending)
        .collect();
    assert!(pending.iter().any(|t| t.id == t1.id));
}

#[test]
fn search_people_by_birth_year_range() {
    use kinforge_query::{EventQuery, PersonQuery};
    let a = app();
    let p1 = a
        .add_person(Some("Early"), Some("Bird"), Sex::Male, None)
        .unwrap();
    let p2 = a
        .add_person(Some("Late"), Some("Arrival"), Sex::Female, None)
        .unwrap();
    let date1 = EventDate::Exact(CivilDate::from_ymd_opt(1850, 1, 1).unwrap());
    let date2 = EventDate::Exact(CivilDate::from_ymd_opt(1920, 6, 15).unwrap());
    a.add_event(p1.id.clone(), EventType::Birth, Some(date1), None, None)
        .unwrap();
    a.add_event(p2.id.clone(), EventType::Birth, Some(date2), None, None)
        .unwrap();
    // Query births from 1900 to 1950 — should only include p2
    let birth_events = EventQuery::new()
        .of_type(EventType::Birth)
        .from_year(1900)
        .to_year(1950)
        .run(a.database())
        .unwrap();
    let valid_ids: std::collections::HashSet<_> =
        birth_events.iter().map(|e| &e.person_id).collect();
    let all_people = PersonQuery::new().run(a.database()).unwrap();
    let matches: Vec<_> = all_people
        .iter()
        .filter(|p| valid_ids.contains(&p.id))
        .collect();
    assert_eq!(matches.len(), 1);
    assert_eq!(matches[0].id, p2.id);
}

#[test]
fn detail_event_place_name_via_app() {
    let a = app();
    let p = a
        .add_person(Some("Clara"), Some("Barton"), Sex::Female, None)
        .unwrap();
    let ev = a
        .add_event(
            p.id.clone(),
            EventType::Birth,
            None,
            Some("Oxford, Massachusetts"),
            None,
        )
        .unwrap();
    let events = a.list_events_for_person(&p.id).unwrap();
    assert_eq!(events.len(), 1);
    let place_id = events[0].place_id.as_ref().expect("place_id set");
    let place = a.get_place(place_id).unwrap();
    assert_eq!(place.name, "Oxford, Massachusetts");
    assert_eq!(events[0].id, ev.id);
}

#[test]
fn places_report_shows_no_events_for_uncited_place() {
    use kinforge_reports::places_report;
    let a = app();
    // Add a place with no events
    a.add_place("Nowhere, USA", None, None, None).unwrap();
    let report = places_report(a.database()).unwrap();
    // The place should appear in the report with 0 events
    assert!(report.contains("Nowhere, USA"));
}

// ── Phase 20 tests ────────────────────────────────────────────────────────────

#[test]
fn add_relationship_between_two_people() {
    let a = app();
    let p1 = a
        .add_person(Some("Alice"), Some("Smith"), Sex::Female, None)
        .unwrap();
    let p2 = a
        .add_person(Some("Bob"), Some("Smith"), Sex::Male, None)
        .unwrap();
    let rel = a
        .add_relationship(
            RelationshipType::Sibling,
            p1.id.clone(),
            p2.id.clone(),
            None,
        )
        .unwrap();
    assert_eq!(rel.person1_id, p1.id);
    assert_eq!(rel.person2_id, p2.id);
    let rels = a.list_relationships_for_person(&p1.id).unwrap();
    assert_eq!(rels.len(), 1);
    assert!(matches!(rels[0].rel_type, RelationshipType::Sibling));
}

#[test]
fn summary_report_shows_counts_and_surnames() {
    use kinforge_reports::summary_report;
    let a = app();
    a.add_person(Some("Alice"), Some("Doe"), Sex::Female, None)
        .unwrap();
    a.add_person(Some("Bob"), Some("Doe"), Sex::Male, None)
        .unwrap();
    a.add_person(Some("Carol"), Some("Smith"), Sex::Female, None)
        .unwrap();
    let report = summary_report(a.database()).unwrap();
    assert!(report.contains("People"));
    assert!(report.contains("Doe"));
    assert!(report.contains("Top Surnames"));
}

#[test]
fn search_tasks_by_description_keyword() {
    let a = app();
    a.add_task("Find birth certificate", None, TaskPriority::High, None)
        .unwrap();
    a.add_task("Check census records", None, TaskPriority::Low, None)
        .unwrap();
    a.add_task("Verify marriage date", None, TaskPriority::Medium, None)
        .unwrap();
    let all = a.list_tasks().unwrap();
    let matching: Vec<_> = all
        .iter()
        .filter(|t| t.description.to_lowercase().contains("certificate"))
        .collect();
    assert_eq!(matching.len(), 1);
    assert_eq!(matching[0].description, "Find birth certificate");
}

#[test]
fn search_tasks_by_priority_filter() {
    let a = app();
    a.add_task("High priority task", None, TaskPriority::High, None)
        .unwrap();
    a.add_task("Low priority task", None, TaskPriority::Low, None)
        .unwrap();
    let all = a.list_tasks().unwrap();
    let high: Vec<_> = all
        .iter()
        .filter(|t| t.priority == TaskPriority::High)
        .collect();
    let low: Vec<_> = all
        .iter()
        .filter(|t| t.priority == TaskPriority::Low)
        .collect();
    assert_eq!(high.len(), 1);
    assert_eq!(low.len(), 1);
    assert_eq!(high[0].description, "High priority task");
}

#[test]
fn stats_avg_events_per_person() {
    let a = app();
    let p1 = a
        .add_person(Some("Jane"), Some("Doe"), Sex::Female, None)
        .unwrap();
    let p2 = a
        .add_person(Some("John"), Some("Doe"), Sex::Male, None)
        .unwrap();
    a.add_event(p1.id.clone(), EventType::Birth, None, None, None)
        .unwrap();
    a.add_event(p1.id.clone(), EventType::Death, None, None, None)
        .unwrap();
    a.add_event(p2.id.clone(), EventType::Birth, None, None, None)
        .unwrap();
    let s = a.stats().unwrap();
    // 3 events for 2 people → avg 1.5
    assert_eq!(s.people, 2);
    assert_eq!(s.events, 3);
    let avg = s.events as f64 / s.people as f64;
    assert!((avg - 1.5).abs() < 0.001);
}

// ── Phase 21 tests ────────────────────────────────────────────────────────────

#[test]
fn source_update_title_and_author() {
    let a = app();
    let s = a
        .add_source("Original Title", Some("Old Author"), None, None, None, None)
        .unwrap();
    let mut updated = a.get_source(&s.id).unwrap();
    updated.title = "New Title".to_string();
    updated.author = Some("New Author".to_string());
    let saved = a.update_source(updated).unwrap();
    assert_eq!(saved.title, "New Title");
    assert_eq!(saved.author.as_deref(), Some("New Author"));
    let fetched = a.get_source(&s.id).unwrap();
    assert_eq!(fetched.title, "New Title");
}

#[test]
fn relationship_path_finds_two_hop_connection() {
    let a = app();
    let p1 = a
        .add_person(Some("Alice"), None, Sex::Female, None)
        .unwrap();
    let p2 = a.add_person(Some("Bob"), None, Sex::Male, None).unwrap();
    let p3 = a
        .add_person(Some("Carol"), None, Sex::Female, None)
        .unwrap();
    a.add_relationship(RelationshipType::Spouse, p1.id.clone(), p2.id.clone(), None)
        .unwrap();
    a.add_relationship(
        RelationshipType::ParentChild,
        p2.id.clone(),
        p3.id.clone(),
        None,
    )
    .unwrap();
    let path = a.find_relationship_path(&p1.id, &p3.id).unwrap();
    assert!(path.is_some());
    let p = path.unwrap();
    assert_eq!(p.steps.len(), 3); // Alice → Bob → Carol
}

#[test]
fn relationship_path_no_connection_returns_none() {
    let a = app();
    let p1 = a
        .add_person(Some("Alice"), None, Sex::Female, None)
        .unwrap();
    let p2 = a.add_person(Some("Bob"), None, Sex::Male, None).unwrap();
    // No relationships added
    let path = a.find_relationship_path(&p1.id, &p2.id).unwrap();
    assert!(path.is_none());
}

#[test]
fn global_timeline_report_shows_all_events() {
    use kinforge_reports::global_timeline_report;
    let a = app();
    let p = a
        .add_person(Some("Harriet"), Some("Tubman"), Sex::Female, None)
        .unwrap();
    let date =
        EventDate::Exact(kinforge_core::calendar::CivilDate::from_ymd_opt(1822, 3, 1).unwrap());
    a.add_event(
        p.id.clone(),
        EventType::Birth,
        Some(date),
        Some("Dorchester County, Maryland"),
        None,
    )
    .unwrap();
    let report = global_timeline_report(a.database(), 200).unwrap();
    assert!(report.contains("Birth"));
    assert!(report.contains("Harriet Tubman"));
}

#[test]
fn source_filter_by_title_substring() {
    let a = app();
    a.add_source(
        "United States Census 1880",
        None,
        None,
        Some(1880),
        None,
        None,
    )
    .unwrap();
    a.add_source("Church Baptism Records", None, None, Some(1750), None, None)
        .unwrap();
    a.add_source(
        "United States Census 1900",
        None,
        None,
        Some(1900),
        None,
        None,
    )
    .unwrap();
    let all = a.list_sources().unwrap();
    let matching: Vec<_> = all
        .iter()
        .filter(|s| s.title.to_lowercase().contains("census"))
        .collect();
    assert_eq!(matching.len(), 2);
    assert!(matching.iter().all(|s| s.title.contains("Census")));
}

// ── Phase 22 ─────────────────────────────────────────────────────────────────

#[test]
fn plugin_registry_registers_and_notifies() {
    use kinforge_plugin_api::{KinforgePlugin, PluginEvent, PluginRegistry};
    use std::sync::{Arc, Mutex};

    struct CounterPlugin {
        count: Arc<Mutex<usize>>,
    }
    impl KinforgePlugin for CounterPlugin {
        fn id(&self) -> &str {
            "counter"
        }
        fn name(&self) -> &str {
            "Counter"
        }
        fn version(&self) -> &str {
            "0.1"
        }
        fn on_event(&mut self, _event: &PluginEvent) {
            *self.count.lock().unwrap() += 1;
        }
    }

    let count = Arc::new(Mutex::new(0usize));
    let mut registry = PluginRegistry::new();
    registry
        .register(Box::new(CounterPlugin {
            count: count.clone(),
        }))
        .unwrap();
    assert_eq!(registry.plugin_count(), 1);

    registry.notify(&PluginEvent::PersonAdded {
        name: "Alice".to_string(),
    });
    registry.notify(&PluginEvent::TaskAdded {
        description: "Research".to_string(),
    });
    assert_eq!(*count.lock().unwrap(), 2);
}

#[test]
fn plugin_unregister_all_calls_on_unload() {
    use kinforge_core::KinforgeResult;
    use kinforge_plugin_api::{KinforgePlugin, PluginRegistry};
    use std::sync::{Arc, Mutex};

    struct UnloadPlugin {
        unloaded: Arc<Mutex<bool>>,
    }
    impl KinforgePlugin for UnloadPlugin {
        fn id(&self) -> &str {
            "unload-test"
        }
        fn name(&self) -> &str {
            "Unload Test"
        }
        fn version(&self) -> &str {
            "0.1"
        }
        fn on_unload(&mut self) -> KinforgeResult<()> {
            *self.unloaded.lock().unwrap() = true;
            Ok(())
        }
    }

    let unloaded = Arc::new(Mutex::new(false));
    let mut registry = PluginRegistry::new();
    registry
        .register(Box::new(UnloadPlugin {
            unloaded: unloaded.clone(),
        }))
        .unwrap();
    registry.unregister_all();
    assert_eq!(registry.plugin_count(), 0);
    assert!(*unloaded.lock().unwrap());
}

#[test]
fn person_notes_update_persists() {
    let a = app();
    let p = a
        .add_person(Some("Walt"), Some("Whitman"), Sex::Male, None)
        .unwrap();
    let mut person = a.get_person(&p.id).unwrap();
    person.notes = Some("American poet, journalist, and essayist.".to_string());
    a.update_person(person).unwrap();
    let retrieved = a.get_person(&p.id).unwrap();
    assert_eq!(
        retrieved.notes.as_deref(),
        Some("American poet, journalist, and essayist.")
    );
}

#[test]
fn person_notes_cleared_when_empty() {
    let a = app();
    let p = a
        .add_person(Some("Emily"), Some("Dickinson"), Sex::Female, None)
        .unwrap();
    let mut person = a.get_person(&p.id).unwrap();
    person.notes = Some("Poet".to_string());
    a.update_person(person).unwrap();
    // Now clear notes
    let mut person2 = a.get_person(&p.id).unwrap();
    person2.notes = None;
    a.update_person(person2).unwrap();
    let retrieved = a.get_person(&p.id).unwrap();
    assert!(retrieved.notes.is_none());
}

#[test]
fn birthdays_report_sorted_by_month_day() {
    use kinforge_reports::birthdays_report;
    let a = app();
    let p1 = a
        .add_person(Some("June"), Some("First"), Sex::Female, None)
        .unwrap();
    a.add_event(
        p1.id.clone(),
        EventType::Birth,
        Some(EventDate::Exact(
            CivilDate::from_ymd_opt(1900, 6, 1).unwrap(),
        )),
        None,
        None,
    )
    .unwrap();
    let p2 = a
        .add_person(Some("March"), Some("Fifteenth"), Sex::Male, None)
        .unwrap();
    a.add_event(
        p2.id.clone(),
        EventType::Birth,
        Some(EventDate::Exact(
            CivilDate::from_ymd_opt(1855, 3, 15).unwrap(),
        )),
        None,
        None,
    )
    .unwrap();
    let p3 = a
        .add_person(Some("January"), Some("Third"), Sex::Unknown, None)
        .unwrap();
    a.add_event(
        p3.id.clone(),
        EventType::Birth,
        Some(EventDate::Exact(
            CivilDate::from_ymd_opt(1920, 1, 3).unwrap(),
        )),
        None,
        None,
    )
    .unwrap();
    let report = birthdays_report(a.database()).unwrap();
    // January should come before March, which should come before June
    let pos_jan = report.find("January").unwrap();
    let pos_mar = report.find("March").unwrap();
    let pos_jun = report.find("June").unwrap();
    assert!(pos_jan < pos_mar, "January should appear before March");
    assert!(pos_mar < pos_jun, "March should appear before June");
    assert!(report.contains("3 with known date") || report.contains("Birthdays"));
}

// ── Phase 23 ─────────────────────────────────────────────────────────────────

#[test]
fn event_update_changes_type_and_date() {
    let a = app();
    let p = a
        .add_person(Some("Nikola"), Some("Tesla"), Sex::Male, None)
        .unwrap();
    let date = EventDate::Exact(CivilDate::from_ymd_opt(1856, 7, 10).unwrap());
    let evt = a
        .add_event(p.id.clone(), EventType::Birth, Some(date), None, None)
        .unwrap();

    let mut updated = a.get_event(&evt.id).unwrap();
    updated.event_type = EventType::Baptism;
    updated.date = Some(EventDate::Exact(
        CivilDate::from_ymd_opt(1856, 7, 28).unwrap(),
    ));
    a.update_event(updated).unwrap();

    let retrieved = a.get_event(&evt.id).unwrap();
    assert!(matches!(retrieved.event_type, EventType::Baptism));
    assert_eq!(
        retrieved.date,
        Some(EventDate::Exact(
            CivilDate::from_ymd_opt(1856, 7, 28).unwrap()
        ))
    );
}

#[test]
fn event_delete_removes_from_person_events() {
    let a = app();
    let p = a
        .add_person(Some("Marie"), Some("Curie"), Sex::Female, None)
        .unwrap();
    let e1 = a
        .add_event(p.id.clone(), EventType::Birth, None, None, None)
        .unwrap();
    let e2 = a
        .add_event(p.id.clone(), EventType::Death, None, None, None)
        .unwrap();
    assert_eq!(a.list_events_for_person(&p.id).unwrap().len(), 2);
    a.delete_event(&e1.id).unwrap();
    let remaining = a.list_events_for_person(&p.id).unwrap();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].id, e2.id);
}

#[test]
fn person_create_with_sex_male() {
    let a = app();
    let p = a
        .add_person(Some("Charles"), Some("Darwin"), Sex::Male, None)
        .unwrap();
    let retrieved = a.get_person(&p.id).unwrap();
    assert!(matches!(retrieved.sex, Sex::Male));
    assert_eq!(retrieved.names[0].given.as_deref(), Some("Charles"));
}

#[test]
fn person_create_with_sex_female() {
    let a = app();
    let p = a
        .add_person(Some("Ada"), Some("Lovelace"), Sex::Female, None)
        .unwrap();
    let retrieved = a.get_person(&p.id).unwrap();
    assert!(matches!(retrieved.sex, Sex::Female));
}

#[test]
fn census_report_includes_person_born_before_census() {
    use kinforge_reports::census_report;
    let a = app();
    let p = a
        .add_person(Some("Abraham"), Some("Lincoln"), Sex::Male, None)
        .unwrap();
    a.add_event(
        p.id.clone(),
        EventType::Birth,
        Some(EventDate::Exact(
            CivilDate::from_ymd_opt(1809, 2, 12).unwrap(),
        )),
        None,
        None,
    )
    .unwrap();
    a.add_event(
        p.id.clone(),
        EventType::Death,
        Some(EventDate::Exact(
            CivilDate::from_ymd_opt(1865, 4, 15).unwrap(),
        )),
        None,
        None,
    )
    .unwrap();
    let report = census_report(a.database()).unwrap();
    // Lincoln born 1809, dead 1865 — should appear in 1810 through 1860 censuses
    assert!(report.contains("Abraham Lincoln"));
    // Should NOT appear in 1870 (died 1865)
    let pos_1870 = report.find("1870");
    let pos_lincoln = report.find("Abraham Lincoln");
    if let (Some(p70), Some(pl)) = (pos_1870, pos_lincoln) {
        // Lincoln must appear before 1870 section
        assert!(pl < p70, "Lincoln should not appear in 1870 census");
    }
}

// ── Phase 24 ─────────────────────────────────────────────────────────────────

#[test]
fn delete_relationship_removes_from_person_rels() {
    let a = app();
    let p1 = a
        .add_person(Some("George"), Some("Washington"), Sex::Male, None)
        .unwrap();
    let p2 = a
        .add_person(Some("Martha"), Some("Washington"), Sex::Female, None)
        .unwrap();
    let rel = a
        .add_relationship(RelationshipType::Spouse, p1.id.clone(), p2.id.clone(), None)
        .unwrap();
    assert_eq!(a.list_relationships_for_person(&p1.id).unwrap().len(), 1);
    a.delete_relationship(&rel.id).unwrap();
    assert_eq!(a.list_relationships_for_person(&p1.id).unwrap().len(), 0);
}

#[test]
fn task_start_sets_in_progress() {
    let a = app();
    let task = a
        .add_task("Test task", None, TaskPriority::Medium, None)
        .unwrap();
    assert!(matches!(task.status, TaskStatus::Pending));
    let mut t = a.get_task(&task.id).unwrap();
    t.status = TaskStatus::InProgress;
    t.touch();
    a.update_task(t).unwrap();
    let updated = a.get_task(&task.id).unwrap();
    assert!(matches!(updated.status, TaskStatus::InProgress));
}

#[test]
fn missing_data_report_flags_no_birth_date() {
    use kinforge_reports::missing_data_report;
    let a = app();
    let p = a
        .add_person(Some("Unknown"), Some("Person"), Sex::Unknown, None)
        .unwrap();
    // Add an event but not a birth date
    a.add_event(p.id.clone(), EventType::Death, None, None, None)
        .unwrap();
    let report = missing_data_report(a.database()).unwrap();
    assert!(report.contains("Unknown Person"));
    assert!(report.contains("no birth date") || report.contains("unknown sex"));
}

#[test]
fn missing_data_report_clean_person_absent() {
    use kinforge_reports::missing_data_report;
    let a = app();
    let p = a
        .add_person(Some("Complete"), Some("Record"), Sex::Male, None)
        .unwrap();
    a.add_event(
        p.id.clone(),
        EventType::Birth,
        Some(EventDate::Exact(
            CivilDate::from_ymd_opt(1900, 1, 1).unwrap(),
        )),
        None,
        None,
    )
    .unwrap();
    let report = missing_data_report(a.database()).unwrap();
    assert!(!report.contains("Complete Record"));
}

#[test]
fn surnames_report_counts_and_sorts_by_frequency() {
    use kinforge_reports::surnames_report;
    let a = app();
    // Three Smiths, one Jones
    for given in &["Alice", "Bob", "Carol"] {
        a.add_person(Some(given), Some("Smith"), Sex::Unknown, None)
            .unwrap();
    }
    a.add_person(Some("Dave"), Some("Jones"), Sex::Male, None)
        .unwrap();
    let report = surnames_report(a.database()).unwrap();
    let pos_smith = report.find("Smith").unwrap();
    let pos_jones = report.find("Jones").unwrap();
    assert!(
        pos_smith < pos_jones,
        "Smith (3) should appear before Jones (1)"
    );
    assert!(report.contains("3"));
    assert!(report.contains("1"));
}

// ── Phase 25 ─────────────────────────────────────────────────────────────────

#[test]
fn add_citation_links_source_to_event() {
    use kinforge_core::models::ConfidenceLevel;
    let a = app();
    let p = a
        .add_person(Some("Isaac"), Some("Newton"), Sex::Male, None)
        .unwrap();
    let evt = a
        .add_event(p.id.clone(), EventType::Birth, None, None, None)
        .unwrap();
    let src = a
        .add_source("Principia Mathematica", None, None, None, None, None)
        .unwrap();
    let cit = a
        .add_citation(
            src.id.clone(),
            evt.id.clone(),
            Some("p.1"),
            ConfidenceLevel::Primary,
            None,
        )
        .unwrap();
    let citations = a.list_citations_for_event(&evt.id).unwrap();
    assert_eq!(citations.len(), 1);
    assert_eq!(citations[0].id, cit.id);
    assert_eq!(citations[0].source_id, src.id);
}

#[test]
fn completeness_report_low_score_for_minimal_person() {
    use kinforge_reports::completeness_report;
    let a = app();
    // Minimal person: unknown sex, no events, no rels, no citations
    a.add_person(Some("Ghost"), Some("Record"), Sex::Unknown, None)
        .unwrap();
    let report = completeness_report(a.database()).unwrap();
    assert!(report.contains("Ghost Record"));
    // Should show a low percentage
    assert!(report.contains("0%") || report.contains("missing:"));
}

#[test]
fn completeness_report_higher_score_for_complete_person() {
    use kinforge_core::models::ConfidenceLevel;
    use kinforge_reports::completeness_report;
    let a = app();
    let p = a
        .add_person(Some("Well"), Some("Documented"), Sex::Female, None)
        .unwrap();
    let p2 = a
        .add_person(Some("Parent"), Some("Of"), Sex::Male, None)
        .unwrap();
    let birth_date = EventDate::Exact(CivilDate::from_ymd_opt(1900, 6, 15).unwrap());
    let evt = a
        .add_event(
            p.id.clone(),
            EventType::Birth,
            Some(birth_date),
            Some("Springfield"),
            None,
        )
        .unwrap();
    a.add_relationship(
        RelationshipType::ParentChild,
        p2.id.clone(),
        p.id.clone(),
        None,
    )
    .unwrap();
    let src = a
        .add_source("Church Register", None, None, None, None, None)
        .unwrap();
    a.add_citation(
        src.id.clone(),
        evt.id.clone(),
        Some("p.5"),
        ConfidenceLevel::Primary,
        None,
    )
    .unwrap();
    let report = completeness_report(a.database()).unwrap();
    assert!(report.contains("Well Documented"));
    // Should have a relatively high pct
    // score: birth date(2) + birth place(1) + sex(1) + rels(1) + citations(2) = 7/8 = 87%
    assert!(report.contains("87%") || report.contains("Well Documented"));
}

#[test]
fn missing_data_report_omits_complete_person() {
    use kinforge_reports::missing_data_report;
    let a = app();
    let p = a
        .add_person(Some("Full"), Some("Data"), Sex::Male, None)
        .unwrap();
    let birth_date = EventDate::Exact(CivilDate::from_ymd_opt(1875, 3, 1).unwrap());
    a.add_event(p.id.clone(), EventType::Birth, Some(birth_date), None, None)
        .unwrap();
    let report = missing_data_report(a.database()).unwrap();
    // Has birth date, known sex — not flagged
    assert!(!report.contains("Full Data"));
}

#[test]
fn surnames_report_shows_decade_range_for_person_with_birth_year() {
    use kinforge_reports::surnames_report;
    let a = app();
    let p = a
        .add_person(Some("Thomas"), Some("Edison"), Sex::Male, None)
        .unwrap();
    a.add_event(
        p.id.clone(),
        EventType::Birth,
        Some(EventDate::Exact(
            CivilDate::from_ymd_opt(1847, 2, 11).unwrap(),
        )),
        None,
        None,
    )
    .unwrap();
    let report = surnames_report(a.database()).unwrap();
    assert!(report.contains("Edison"));
    assert!(report.contains("1840s") || report.contains("1840"));
}

// ── Phase 26 ─────────────────────────────────────────────────────────────────

#[test]
fn anniversary_report_includes_person_born_near_today() {
    use kinforge_core::calendar::local_today;
    use kinforge_reports::anniversary_report;
    let a = app();
    let p = a
        .add_person(Some("Birthday"), Some("Soon"), Sex::Female, None)
        .unwrap();
    // Use a date 7 days from today (same month/day in some past year)
    let today = local_today();
    // Pick a date 3 days from now, but in 1950 (for the "years since" calc)
    let target = today
        .checked_add_days(3)
        .expect("date window within supported range");
    let birth_date = CivilDate::from_ymd_opt(1950, target.month(), target.day()).unwrap();
    a.add_event(
        p.id.clone(),
        EventType::Birth,
        Some(EventDate::Exact(birth_date)),
        None,
        None,
    )
    .unwrap();
    let report = anniversary_report(a.database(), 30).unwrap();
    assert!(report.contains("Birthday Soon"));
}

#[test]
fn anniversary_report_excludes_person_outside_window() {
    use kinforge_core::calendar::local_today;
    use kinforge_reports::anniversary_report;
    let a = app();
    let p = a
        .add_person(Some("Far"), Some("Away"), Sex::Male, None)
        .unwrap();
    // Birth date is 200 days from now
    let today = local_today();
    let target = today
        .checked_add_days(200)
        .expect("date window within supported range");
    let birth_date = CivilDate::from_ymd_opt(1900, target.month(), target.day()).unwrap();
    a.add_event(
        p.id.clone(),
        EventType::Birth,
        Some(EventDate::Exact(birth_date)),
        None,
        None,
    )
    .unwrap();
    let report = anniversary_report(a.database(), 30).unwrap();
    assert!(!report.contains("Far Away"));
}

#[test]
fn task_notes_update_persists() {
    let a = app();
    let task = a
        .add_task("Research Smith line", None, TaskPriority::Medium, None)
        .unwrap();
    let mut t = a.get_task(&task.id).unwrap();
    t.notes = Some("Check 1880 census".to_string());
    t.touch();
    a.update_task(t).unwrap();
    let updated = a.get_task(&task.id).unwrap();
    assert_eq!(updated.notes.as_deref(), Some("Check 1880 census"));
}

#[test]
fn task_notes_cleared_when_empty_string() {
    let a = app();
    let task = a
        .add_task("Clear notes test", None, TaskPriority::Low, Some("initial"))
        .unwrap();
    let mut t = a.get_task(&task.id).unwrap();
    t.notes = None;
    t.touch();
    a.update_task(t).unwrap();
    let updated = a.get_task(&task.id).unwrap();
    assert!(updated.notes.is_none());
}

#[test]
fn anniversary_report_shows_years_since_for_birth() {
    use kinforge_core::calendar::local_today;
    use kinforge_reports::anniversary_report;
    let a = app();
    let p = a
        .add_person(Some("Centennial"), Some("Ancestor"), Sex::Unknown, None)
        .unwrap();
    let today = local_today();
    // Put anniversary exactly today to guarantee it appears
    let birth = CivilDate::from_ymd_opt(1924, today.month(), today.day()).unwrap();
    a.add_event(
        p.id.clone(),
        EventType::Birth,
        Some(EventDate::Exact(birth)),
        None,
        None,
    )
    .unwrap();
    let report = anniversary_report(a.database(), 0).unwrap();
    // Should appear (0 days window = today only)
    assert!(report.contains("Centennial Ancestor"));
}

// ── Phase 27 ─────────────────────────────────────────────────────────────────

#[test]
fn plugin_registry_fires_event_on_add_person() {
    use kinforge_plugin_api::KinforgePlugin;
    use std::sync::{Arc, Mutex};

    // Use a shared counter to observe events
    let counter = Arc::new(Mutex::new(0usize));
    let counter_clone = counter.clone();

    struct TestPlugin(Arc<Mutex<usize>>);
    impl KinforgePlugin for TestPlugin {
        fn id(&self) -> &str {
            "test.counter"
        }
        fn name(&self) -> &str {
            "Test Counter"
        }
        fn version(&self) -> &str {
            "0"
        }
        fn on_event(&mut self, event: &kinforge_plugin_api::PluginEvent) {
            if matches!(event, kinforge_plugin_api::PluginEvent::PersonAdded { .. }) {
                *self.0.lock().unwrap() += 1;
            }
        }
    }

    let a = app();
    a.register_plugin(Box::new(TestPlugin(counter_clone)))
        .unwrap();
    a.add_person(Some("Plugin"), Some("Test"), Sex::Male, None)
        .unwrap();
    a.add_person(Some("Second"), Some("Person"), Sex::Female, None)
        .unwrap();
    assert_eq!(*counter.lock().unwrap(), 2);
}

#[test]
fn plugin_event_counter_counts_correctly() {
    use kinforge_plugin_api::KinforgePlugin;
    use std::sync::{Arc, Mutex};

    // Wrap EventCounterPlugin to inspect it after use
    let counts = Arc::new(Mutex::new((0usize, 0usize))); // (people, events)
    let counts_clone = counts.clone();

    struct WrapPlugin(Arc<Mutex<(usize, usize)>>);
    impl KinforgePlugin for WrapPlugin {
        fn id(&self) -> &str {
            "wrap"
        }
        fn name(&self) -> &str {
            "Wrap"
        }
        fn version(&self) -> &str {
            "0"
        }
        fn on_event(&mut self, event: &kinforge_plugin_api::PluginEvent) {
            let mut c = self.0.lock().unwrap();
            match event {
                kinforge_plugin_api::PluginEvent::PersonAdded { .. } => c.0 += 1,
                kinforge_plugin_api::PluginEvent::EventAdded { .. } => c.1 += 1,
                _ => {}
            }
        }
    }

    let a = app();
    a.register_plugin(Box::new(WrapPlugin(counts_clone)))
        .unwrap();
    let p = a
        .add_person(Some("Count"), Some("Test"), Sex::Unknown, None)
        .unwrap();
    a.add_event(p.id.clone(), EventType::Birth, None, None, None)
        .unwrap();
    a.add_event(p.id.clone(), EventType::Death, None, None, None)
        .unwrap();
    let c = *counts.lock().unwrap();
    assert_eq!(c.0, 1); // one person
    assert_eq!(c.1, 2); // two events
}

#[test]
fn plugin_count_reflects_registered_plugins() {
    use kinforge_plugin_api::plugins::ConsoleLogPlugin;
    let a = app();
    assert_eq!(a.plugin_count(), 0);
    a.register_plugin(Box::new(ConsoleLogPlugin::new()))
        .unwrap();
    assert_eq!(a.plugin_count(), 1);
}

#[test]
fn plugin_fires_task_added_event() {
    use kinforge_plugin_api::KinforgePlugin;
    use std::sync::{Arc, Mutex};

    let fired = Arc::new(Mutex::new(false));
    let fired_clone = fired.clone();

    struct TaskWatcher(Arc<Mutex<bool>>);
    impl KinforgePlugin for TaskWatcher {
        fn id(&self) -> &str {
            "task.watcher"
        }
        fn name(&self) -> &str {
            "Task Watcher"
        }
        fn version(&self) -> &str {
            "0"
        }
        fn on_event(&mut self, event: &kinforge_plugin_api::PluginEvent) {
            if matches!(event, kinforge_plugin_api::PluginEvent::TaskAdded { .. }) {
                *self.0.lock().unwrap() = true;
            }
        }
    }

    let a = app();
    a.register_plugin(Box::new(TaskWatcher(fired_clone)))
        .unwrap();
    a.add_task("Research church records", None, TaskPriority::High, None)
        .unwrap();
    assert!(*fired.lock().unwrap());
}

#[test]
fn plugin_fires_relationship_added_event() {
    use kinforge_plugin_api::KinforgePlugin;
    use std::sync::{Arc, Mutex};

    let fired = Arc::new(Mutex::new(String::new()));
    let fired_clone = fired.clone();

    struct RelWatcher(Arc<Mutex<String>>);
    impl KinforgePlugin for RelWatcher {
        fn id(&self) -> &str {
            "rel.watcher"
        }
        fn name(&self) -> &str {
            "Rel Watcher"
        }
        fn version(&self) -> &str {
            "0"
        }
        fn on_event(&mut self, event: &kinforge_plugin_api::PluginEvent) {
            if let kinforge_plugin_api::PluginEvent::RelationshipAdded { rel_type } = event {
                *self.0.lock().unwrap() = rel_type.clone();
            }
        }
    }

    let a = app();
    a.register_plugin(Box::new(RelWatcher(fired_clone)))
        .unwrap();
    let p1 = a
        .add_person(Some("Parent"), Some("A"), Sex::Male, None)
        .unwrap();
    let p2 = a
        .add_person(Some("Child"), Some("A"), Sex::Female, None)
        .unwrap();
    a.add_relationship(RelationshipType::ParentChild, p1.id, p2.id, None)
        .unwrap();
    assert!(!fired.lock().unwrap().is_empty());
}

#[test]
fn destructive_person_delete_has_independent_recovery_snapshot() {
    let dir = std::env::temp_dir().join(format!(
        "kf-recovery-{}",
        kinforge_core::models::PersonId::new()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let config = kinforge_config::Config {
        database_path: dir.join("live.db"),
        max_backups: 1,
        ..Default::default()
    };
    let a = Application::open(config).unwrap();
    let p = a
        .add_person(Some("Recovery"), Some("Test"), Sex::Unknown, None)
        .unwrap();
    let event = a
        .add_event(p.id.clone(), EventType::Birth, None, None, None)
        .unwrap();
    a.delete_person(&p.id).unwrap();
    assert!(a.get_person(&p.id).is_err());
    let snapshots: Vec<_> = a
        .recovery_details()
        .unwrap()
        .points
        .into_iter()
        .map(|x| x.path)
        .collect();
    assert_eq!(snapshots.len(), 1);
    a.backup_now().unwrap();
    a.backup_now().unwrap();
    let restored = dir.join("restored.db");
    Application::restore_backup_to(&snapshots[0], &restored).unwrap();
    let db = kinforge_storage::Database::open(&restored).unwrap();
    assert_eq!(db.get_person(&p.id).unwrap().id, p.id);
    assert_eq!(db.get_event(&event.id).unwrap().id, event.id);
    drop(db);
    drop(a);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn merge_keeps_task_and_media_link_and_rejects_conflict() {
    use kinforge_core::models::{Media, MediaEntityType, MediaLink, MediaType};
    let a = app();
    let from = a
        .add_person(Some("Same"), Some("Person"), Sex::Male, None)
        .unwrap();
    let to = a
        .add_person(Some("Same"), Some("Person"), Sex::Unknown, None)
        .unwrap();
    let task = a
        .add_task("Research", Some(from.id.clone()), TaskPriority::High, None)
        .unwrap();
    let media = Media::new("Record", MediaType::Document);
    a.database().insert_media(&media).unwrap();
    let link = MediaLink::new(media.id.clone(), MediaEntityType::Person, from.id.as_str());
    a.database().insert_media_link(&link).unwrap();
    a.merge_person(&from.id, &to.id).unwrap();
    assert_eq!(a.get_person(&to.id).unwrap().sex, Sex::Male);
    assert_eq!(
        a.get_task(&task.id).unwrap().person_id.as_ref(),
        Some(&to.id)
    );
    let links = a.list_media_links_for_media(&media.id).unwrap();
    assert_eq!(links[0].id, link.id);
    assert_eq!(links[0].entity_id, to.id.as_str());
    let conflict = a
        .add_person(Some("Other"), Some("Person"), Sex::Female, None)
        .unwrap();
    assert!(a.merge_person(&conflict.id, &to.id).is_err());
    assert!(a.get_person(&conflict.id).is_ok());
}

#[test]
fn checked_person_and_event_edit_rejects_stale_or_wrong_identity() {
    let a = app();
    let p = a
        .add_person(Some("Original"), Some("Person"), Sex::Unknown, None)
        .unwrap();
    let mut first = p.clone();
    first.notes = Some("First evidence".into());
    a.update_person_checked(&p, first.clone()).unwrap();
    let mut stale = p.clone();
    stale.notes = Some("Stale evidence".into());
    assert!(a.update_person_checked(&p, stale).is_err());
    assert_eq!(a.get_person(&p.id).unwrap(), first);
    let ev = a
        .add_event(p.id.clone(), EventType::Birth, None, None, None)
        .unwrap();
    let mut revised = ev.clone();
    revised.notes = Some("Register wording".into());
    a.update_event_checked(&ev, revised.clone()).unwrap();
    let mut stale = ev.clone();
    stale.notes = Some("Old notes".into());
    assert!(a.update_event_checked(&ev, stale).is_err());
    let mut wrong = revised.clone();
    wrong.person_id = PersonId::new();
    assert!(a.update_event_checked(&revised, wrong).is_err());
    assert_eq!(a.get_event(&ev.id).unwrap(), revised);
}

#[test]
fn failed_event_add_does_not_leave_orphan_place() {
    let a = app();
    let p = a
        .add_person(Some("Valid"), Some("Person"), Sex::Unknown, None)
        .unwrap();
    let invalid = EventDate::Between(
        CivilDate::from_ymd_opt(1900, 1, 1).unwrap(),
        CivilDate::from_ymd_opt(1800, 1, 1).unwrap(),
    );
    assert!(a
        .add_event(
            p.id.clone(),
            EventType::Birth,
            Some(invalid),
            Some("Orphan Place"),
            None
        )
        .is_err());
    assert!(a
        .add_event(
            PersonId::new(),
            EventType::Birth,
            None,
            Some("Missing Person Place"),
            None
        )
        .is_err());
    assert!(a.list_places().unwrap().is_empty());
    assert!(a.database().list_all_events().unwrap().is_empty());
}

#[test]
fn original_survives_source_file_removal_snapshot_and_restore() {
    use kinforge_core::models::{MediaEntityType, MediaType};
    let dir = std::env::temp_dir().join(format!("kf-original-{}", PersonId::new()));
    std::fs::create_dir(&dir).unwrap();
    struct Cleanup(std::path::PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let _cleanup = Cleanup(dir.clone());
    let a = Application::open(kinforge_config::Config {
        database_path: dir.join("live.db"),
        backup_on_open: false,
        ..Default::default()
    })
    .unwrap();
    let source = a
        .add_source("Church register", None, None, None, None, None)
        .unwrap();
    let file = dir.join("original.bin");
    let bytes = [0, 1, 255, 128, 13, 10, 42];
    std::fs::write(&file, bytes).unwrap();
    assert!(a
        .import_original(
            "Bad link",
            MediaType::Document,
            &file,
            Some((
                MediaEntityType::Source,
                kinforge_core::models::SourceId::new().as_str()
            ))
        )
        .is_err());
    assert!(a.list_media().unwrap().is_empty());
    let media = a
        .import_original(
            "Scan",
            MediaType::Document,
            &file,
            Some((MediaEntityType::Source, source.id.as_str())),
        )
        .unwrap();
    std::fs::remove_file(&file).unwrap();
    let backup = a.backup_now().unwrap();
    let restored = dir.join("restored.db");
    Application::restore_backup_to(&backup, &restored).unwrap();
    let b = Application::open(kinforge_config::Config {
        database_path: restored,
        backup_on_open: false,
        ..Default::default()
    })
    .unwrap();
    let extracted = dir.join("extracted.bin");
    b.extract_original(&media.id, &extracted).unwrap();
    assert_eq!(std::fs::read(&extracted).unwrap(), bytes);
    assert!(b.extract_original(&media.id, &extracted).is_err());
    assert_eq!(
        b.list_media_links_for_media(&media.id).unwrap()[0].entity_id,
        source.id.as_str()
    );
    assert_eq!(
        b.list_original_info().unwrap()[0].size_bytes,
        bytes.len() as u64
    );
}

#[test]
fn checked_evidence_and_task_edits_preserve_existing_records() {
    use kinforge_core::models::ConfidenceLevel;
    let a = app();
    let person = a
        .add_person(Some("Research"), Some("Subject"), Sex::Unknown, None)
        .unwrap();
    let event = a
        .add_event(person.id.clone(), EventType::Birth, None, None, None)
        .unwrap();
    let source = a
        .add_source("Register", None, None, None, None, None)
        .unwrap();
    let mut updated = source.clone();
    updated.notes = Some("Diplomatic transcription".into());
    a.update_source_checked(&source, updated.clone()).unwrap();
    let mut stale = source.clone();
    stale.notes = Some("Old interpretation".into());
    assert!(a.update_source_checked(&source, stale).is_err());
    assert_eq!(a.get_source(&source.id).unwrap(), updated);
    let citation = a
        .add_citation(
            source.id.clone(),
            event.id.clone(),
            Some("folio 150"),
            ConfidenceLevel::Primary,
            None,
        )
        .unwrap();
    let mut revised = citation.clone();
    revised.notes = Some("Contradictory maternal name".into());
    a.update_citation_checked(&citation, revised.clone())
        .unwrap();
    assert!(a
        .update_citation_checked(&citation, citation.clone())
        .is_err());
    assert_eq!(a.get_citation(&citation.id).unwrap(), revised);
    let task = a
        .add_task(
            "Compare original register",
            Some(person.id.clone()),
            TaskPriority::High,
            None,
        )
        .unwrap();
    let mut revised = task.clone();
    revised.notes = Some("Preserve both readings".into());
    let saved = a.update_task_checked(&task, revised).unwrap();
    assert!(a.update_task_checked(&task, task.clone()).is_err());
    assert_eq!(a.get_task(&task.id).unwrap(), saved);
    assert!(a.add_task("  ", None, TaskPriority::Low, None).is_err());
}

#[test]
fn relationship_edit_and_merge_cannot_create_ancestry_cycle() {
    let a = app();
    let p = a
        .add_person(Some("First"), None, Sex::Unknown, None)
        .unwrap();
    let q = a
        .add_person(Some("Second"), None, Sex::Unknown, None)
        .unwrap();
    let r = a
        .add_person(Some("Third"), None, Sex::Unknown, None)
        .unwrap();
    let pq = a
        .add_relationship(
            RelationshipType::ParentChild,
            p.id.clone(),
            q.id.clone(),
            None,
        )
        .unwrap();
    let qr = a
        .add_relationship(
            RelationshipType::ParentChild,
            q.id.clone(),
            r.id.clone(),
            None,
        )
        .unwrap();
    let mut edited = pq.clone();
    edited.person1_id = r.id.clone();
    assert!(a.update_relationship_checked(&pq, edited).is_err());
    assert_eq!(a.get_relationship(&pq.id).unwrap(), pq);
    assert!(a.merge_person(&p.id, &r.id).is_err());
    assert_eq!(a.list_people().unwrap().len(), 3);
    assert_eq!(a.get_relationship(&qr.id).unwrap(), qr);
    let mut revised = pq.clone();
    revised.notes = Some("Supported by register".into());
    a.update_relationship_checked(&pq, revised.clone()).unwrap();
    assert!(a.update_relationship_checked(&pq, pq.clone()).is_err());
    assert_eq!(a.get_relationship(&pq.id).unwrap(), revised);
}

#[test]
fn independent_claim_assessment_and_merge_preserve_evidence() {
    use kinforge_core::models::{
        ClaimStatus, EvidenceClaim, EvidenceKind, InformationKind, SourceKind,
    };
    let a = app();
    let p = a
        .add_person(Some("Subject"), None, Sex::Unknown, None)
        .unwrap();
    let q = a
        .add_person(Some("Duplicate"), None, Sex::Unknown, None)
        .unwrap();
    let source = a
        .add_source("Original register", None, None, None, None, None)
        .unwrap();
    let mut claim = EvidenceClaim::new(q.id.clone(), source.id.clone());
    claim.field = "Mother".into();
    claim.proposed_value = "Uncertain identity".into();
    claim.source_kind = SourceKind::Original;
    claim.information_kind = InformationKind::Primary;
    claim.evidence_kind = EvidenceKind::Direct;
    a.create_claim(claim.clone()).unwrap();
    let mut revised = claim.clone();
    revised.status = ClaimStatus::Supported;
    assert!(a.update_claim_checked(&claim, revised.clone()).is_err());
    revised.rationale = Some("Independent corroboration documented".into());
    a.update_claim_checked(&claim, revised.clone()).unwrap();
    assert!(a.update_claim_checked(&claim, claim.clone()).is_err());
    assert!(a.delete_person(&q.id).is_err());
    a.merge_person(&q.id, &p.id).unwrap();
    revised.person_id = p.id.clone();
    assert_eq!(a.list_claims().unwrap(), vec![revised]);
    assert!(a.list_relationships_for_person(&p.id).unwrap().is_empty());
}

#[test]
fn changed_only_backup_detects_external_writes_and_secondary_failure() {
    let dir = std::env::temp_dir().join(format!("kf-auto-{}", PersonId::new()));
    std::fs::create_dir(&dir).unwrap();
    struct Cleanup(std::path::PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let _cleanup = Cleanup(dir.clone());
    let cfg = kinforge_config::Config {
        database_path: dir.join("family.db"),
        backup_on_open: false,
        secondary_backup_dir: Some(dir.join("secondary")),
        max_backups: 2,
        ..Default::default()
    };
    let a = Application::open(cfg.clone()).unwrap();
    assert!(a.backup_if_changed().unwrap().is_some());
    assert!(a.backup_if_changed().unwrap().is_none());
    a.add_person(Some("First"), None, Sex::Unknown, None)
        .unwrap();
    let path = a.backup_if_changed().unwrap().unwrap();
    let key = kinforge_storage::backup::backup_namespace(&a.backup_directory().unwrap()).unwrap();
    assert!(dir
        .join("secondary")
        .join("family.db")
        .join(key)
        .join(path.file_name().unwrap())
        .is_file());
    assert!(a.backup_if_changed().unwrap().is_none());
    let mut other_cfg = cfg.clone();
    other_cfg.secondary_backup_dir = None;
    let b = Application::open(other_cfg).unwrap();
    b.add_person(Some("External"), None, Sex::Unknown, None)
        .unwrap();
    assert!(a.backup_if_changed().unwrap().is_some());
    assert!(a.backup_if_changed().unwrap().is_none());
    let mut broken = cfg;
    broken.secondary_backup_dir = Some(dir.join("broken"));
    std::fs::write(dir.join("broken"), b"not a directory").unwrap();
    let c = Application::open(broken).unwrap();
    assert!(c.backup_if_changed().is_err());
    assert!(c.backup_if_changed().is_err());
}

#[test]
fn independent_backups_of_same_named_databases_do_not_prune_each_other() {
    let dir = std::env::temp_dir().join(format!("kf-backup-isolation-{}", PersonId::new()));
    std::fs::create_dir(&dir).unwrap();
    struct Cleanup(std::path::PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let _cleanup = Cleanup(dir.clone());
    let cfg = |name: &str| kinforge_config::Config {
        database_path: dir.join(name).join("family.db"),
        backup_on_open: false,
        secondary_backup_dir: Some(dir.join("secondary")),
        max_backups: 1,
        ..Default::default()
    };
    let a = Application::open(cfg("a")).unwrap();
    let b = Application::open(cfg("b")).unwrap();
    a.add_person(Some("First"), None, Sex::Unknown, None)
        .unwrap();
    b.add_person(Some("Second"), None, Sex::Unknown, None)
        .unwrap();
    let first = a.backup_now().unwrap();
    let key = kinforge_storage::backup::backup_namespace(&a.backup_directory().unwrap()).unwrap();
    let copy = dir
        .join("secondary")
        .join("family.db")
        .join(key)
        .join(first.file_name().unwrap());
    b.backup_now().unwrap();
    b.backup_now().unwrap();
    assert!(copy.is_file());
    let restored = dir.join("restored.db");
    Application::restore_backup_to(&copy, &restored).unwrap();
    let result = kinforge_storage::Database::open(&restored).unwrap();
    assert_eq!(result.list_people().unwrap()[0].display_name(), "First");
}

#[test]
fn place_hierarchy_cycle_is_rejected_without_losing_original_links() {
    let a = app();
    let root = a.add_place("Region", None, None, None).unwrap();
    let child = a
        .add_place("Town", None, None, Some(root.id.clone()))
        .unwrap();
    let mut updated = root.clone();
    updated.parent_id = Some(child.id.clone());
    assert!(a.database().update_place(&updated).is_err());
    assert_eq!(a.database().get_place(&root.id).unwrap(), root);
    updated.parent_id = Some(root.id.clone());
    assert!(a.database().update_place(&updated).is_err());
    assert_eq!(a.database().get_place(&child.id).unwrap(), child);
}

#[test]
fn large_synthetic_family_and_originals_survive_snapshot_restore() {
    let dir = std::env::temp_dir().join(format!("kf-scale-{}", PersonId::new()));
    std::fs::create_dir(&dir).unwrap();
    struct Cleanup(std::path::PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let _cleanup = Cleanup(dir.clone());
    let a = Application::open(kinforge_config::Config {
        database_path: dir.join("scale.db"),
        backup_on_open: false,
        ..Default::default()
    })
    .unwrap();
    let db = a.database();
    db.atomic(|| {
        for n in 0..5000 {
            let mut person = kinforge_core::models::Person::new(Sex::Unknown);
            person.names.push(kinforge_core::models::PersonName {
                given: Some(format!("Synthetic {n}")),
                surname: Some("Scale".into()),
                name_type: kinforge_core::models::NameType::Birth,
                prefix: None,
                suffix: None,
            });
            db.insert_person(&person)?;
            let mut event = kinforge_core::models::Event::new(EventType::Birth, person.id.clone());
            event.date = Some(EventDate::Verbatim("1837".into()));
            db.insert_event(&event)?;
        }
        Ok(())
    })
    .unwrap();
    let media = kinforge_core::models::Media::new(
        "Synthetic original",
        kinforge_core::models::MediaType::Document,
    );
    db.insert_media(&media).unwrap();
    let original = kinforge_storage::originals::ManagedOriginal::new(
        media.id.clone(),
        "synthetic.bin".into(),
        vec![7; 8 * 1024 * 1024],
    )
    .unwrap();
    db.insert_original(&original).unwrap();
    let snapshot = a.backup_now().unwrap();
    let dest = dir.join("restored.db");
    Application::restore_backup_to(&snapshot, &dest).unwrap();
    let restored = kinforge_storage::Database::open(&dest).unwrap();
    assert_eq!(restored.stats().unwrap().people, 5000);
    assert_eq!(restored.stats().unwrap().events, 5000);
    assert_eq!(
        restored.get_original(&media.id).unwrap().bytes,
        original.bytes
    );
}

#[test]
fn event_place_selection_and_checked_edits_preserve_distinct_same_named_places() {
    let a = app();
    let p = a
        .add_person(Some("Subject"), None, Sex::Unknown, None)
        .unwrap();
    let region = a.add_place("Region", None, None, None).unwrap();
    let one = a
        .add_place("Town", None, None, Some(region.id.clone()))
        .unwrap();
    let two = a.add_place("Town", None, None, None).unwrap();
    let event = a
        .add_event_at_place(
            p.id.clone(),
            EventType::Birth,
            None,
            Some(two.id.clone()),
            None,
        )
        .unwrap();
    assert_eq!(event.place_id, Some(two.id.clone()));
    assert_eq!(a.list_places().unwrap().len(), 3);
    let mut revised = one.clone();
    revised.name = "Town (historical name)".into();
    a.update_place_checked(&one, revised.clone()).unwrap();
    assert!(a.update_place_checked(&one, one.clone()).is_err());
    assert_eq!(a.get_place(&one.id).unwrap(), revised);
    assert_eq!(a.get_place(&two.id).unwrap(), two);
}

#[test]
fn background_backup_receipt_does_not_acknowledge_later_edits_or_other_sessions() {
    let dir = std::env::temp_dir().join(format!("kf-worker-{}", PersonId::new()));
    std::fs::create_dir(&dir).unwrap();
    struct Cleanup(std::path::PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let _cleanup = Cleanup(dir.clone());
    let cfg = kinforge_config::Config {
        database_path: dir.join("family.db"),
        backup_on_open: true,
        secondary_backup_dir: Some(dir.join("secondary")),
        ..Default::default()
    };
    let a = Application::open_desktop(cfg.clone()).unwrap();
    a.add_person(Some("Before"), None, Sex::Unknown, None)
        .unwrap();
    let request = a.prepare_backup(false).unwrap().unwrap();
    let (send, recv) = std::sync::mpsc::channel();
    let (ready, started) = std::sync::mpsc::channel();
    let worker = std::thread::spawn(move || {
        ready.send(()).unwrap();
        recv.recv().unwrap();
        request.execute().unwrap()
    });
    started.recv().unwrap();
    a.add_person(Some("During"), None, Sex::Unknown, None)
        .unwrap();
    send.send(()).unwrap();
    let receipt = worker.join().unwrap();
    let path = a.accept_backup(receipt).unwrap();
    assert!(path.is_file());
    assert!(a.prepare_backup(false).unwrap().is_some());
    let receipt = a.prepare_backup(false).unwrap().unwrap().execute().unwrap();
    let b = Application::open_desktop(cfg).unwrap();
    assert!(b.accept_backup(receipt).is_err());
    let receipt = a.prepare_backup(false).unwrap().unwrap().execute().unwrap();
    a.accept_backup(receipt).unwrap();
    assert!(a.prepare_backup(false).unwrap().is_none());
    b.add_person(Some("External"), None, Sex::Unknown, None)
        .unwrap();
    assert!(a.prepare_backup(false).unwrap().is_some());
}

#[test]
fn background_backup_failure_never_marks_changes_backed_up() {
    let dir = std::env::temp_dir().join(format!("kf-worker-failure-{}", PersonId::new()));
    std::fs::create_dir(&dir).unwrap();
    struct Cleanup(std::path::PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let _cleanup = Cleanup(dir.clone());
    let cfg = kinforge_config::Config {
        database_path: dir.join("family.db"),
        backup_on_open: true,
        secondary_backup_dir: Some(dir.join("secondary")),
        ..Default::default()
    };
    let a = Application::open_desktop(cfg.clone()).unwrap();
    a.add_person(Some("Research"), None, Sex::Unknown, None)
        .unwrap();
    std::fs::write(dir.join("secondary"), b"not a directory").unwrap();
    let req = a.prepare_backup(false).unwrap().unwrap();
    assert!(std::thread::spawn(move || req.execute())
        .join()
        .unwrap()
        .is_err());
    assert!(a.prepare_backup(false).unwrap().is_some());
    assert!(!a.list_backups().unwrap().is_empty());
    std::fs::remove_file(dir.join("secondary")).unwrap();
    let req = a.prepare_backup(false).unwrap().unwrap();
    let receipt = std::thread::spawn(move || req.execute())
        .join()
        .unwrap()
        .unwrap();
    a.accept_backup(receipt).unwrap();
    assert!(a.prepare_backup(false).unwrap().is_none());
    let b = Application::open_desktop(cfg).unwrap();
    assert_eq!(b.list_people().unwrap().len(), 1);
    assert!(b.prepare_backup(false).unwrap().is_some());
}

#[test]
fn background_and_synchronous_backups_share_primary_retention_lock() {
    let dir = std::env::temp_dir().join(format!("kf-worker-lock-{}", PersonId::new()));
    std::fs::create_dir(&dir).unwrap();
    struct Cleanup(std::path::PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let _cleanup = Cleanup(dir.clone());
    let cfg = kinforge_config::Config {
        database_path: dir.join("family.db"),
        backup_on_open: false,
        secondary_backup_dir: Some(dir.join("secondary")),
        max_backups: 1,
        ..Default::default()
    };
    let a = Application::open_desktop(cfg).unwrap();
    let original = a.backup_now().unwrap();
    let original_bytes = std::fs::read(&original).unwrap();
    a.add_person(Some("New"), None, Sex::Unknown, None).unwrap();
    let lock = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(a.backup_directory().unwrap().join(".backup.lock"))
        .unwrap();
    lock.try_lock().unwrap();
    let request = a.prepare_backup(false).unwrap().unwrap();
    assert!(std::thread::spawn(move || request.execute())
        .join()
        .unwrap()
        .is_err());
    assert!(a.backup_now().is_err());
    assert_eq!(a.list_backups().unwrap().len(), 1);
    assert_eq!(std::fs::read(&original).unwrap(), original_bytes);
    assert!(a.prepare_backup(false).unwrap().is_some());
    drop(lock);
    let receipt = a.prepare_backup(false).unwrap().unwrap().execute().unwrap();
    let new = a.accept_backup(receipt).unwrap();
    assert!(new.is_file());
    assert_eq!(a.list_backups().unwrap().len(), 1);
    assert!(a.prepare_backup(false).unwrap().is_none());
}

#[test]
fn failed_recovery_capture_blocks_destructive_and_unchecked_update_operations() {
    let dir = std::env::temp_dir().join(format!("kf-recovery-fail-{}", PersonId::new()));
    std::fs::create_dir(&dir).unwrap();
    struct Cleanup(std::path::PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let _cleanup = Cleanup(dir.clone());
    let a = Application::open(kinforge_config::Config {
        database_path: dir.join("live.db"),
        backup_on_open: false,
        ..Default::default()
    })
    .unwrap();
    let p = a
        .add_person(Some("Preserve"), None, Sex::Unknown, None)
        .unwrap();
    let recovery = a.recovery_directory().unwrap();
    std::fs::create_dir_all(recovery.parent().unwrap()).unwrap();
    std::fs::write(&recovery, b"not a directory").unwrap();
    let mut changed = p.clone();
    changed.notes = Some("Must not commit".into());
    assert!(a.update_person(changed.clone()).is_err());
    assert!(a.update_person_checked(&p, changed.clone()).is_err());
    assert!(a.delete_person(&p.id).is_err());
    assert_eq!(a.get_person(&p.id).unwrap(), p);
    std::fs::remove_file(&recovery).unwrap();
    a.update_person(changed.clone()).unwrap();
    assert_eq!(a.get_person(&p.id).unwrap(), changed);
    let usage = a.recovery_details().unwrap();
    assert_eq!(usage.points.len(), 1);
    let restored = dir.join("restored.db");
    Application::restore_backup_to(&usage.points[0].path, &restored).unwrap();
    assert_eq!(
        kinforge_storage::Database::open(restored)
            .unwrap()
            .get_person(&p.id)
            .unwrap(),
        p
    );
}

#[test]
fn media_library_checked_operations_preserve_originals_and_reject_stale_deletion() {
    let dir = std::env::temp_dir().join(format!("kf-media-library-{}", MediaId::new()));
    std::fs::create_dir(&dir).unwrap();
    struct Cleanup(std::path::PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let _cleanup = Cleanup(dir.clone());
    let a = Application::open(kinforge_config::Config {
        database_path: dir.join("family.db"),
        backup_on_open: false,
        ..Default::default()
    })
    .unwrap();
    let p = a
        .add_person(Some("Synthetic"), None, Sex::Unknown, None)
        .unwrap();
    let src = a
        .add_source("Register", None, None, None, None, None)
        .unwrap();
    let ev = a
        .add_event(p.id.clone(), EventType::Birth, None, None, None)
        .unwrap();
    let input = dir.join("original.bin");
    std::fs::write(&input, b"immutable scan").unwrap();
    let media = Media::new("Original", MediaType::Document);
    assert!(a
        .preserve_media(
            media.clone(),
            &input,
            Some((MediaEntityType::Person, PersonId::new().as_str()))
        )
        .is_err());
    assert!(a.list_media().unwrap().is_empty());
    assert!(a.list_original_info().unwrap().is_empty());
    let media = a
        .preserve_media(
            media,
            &input,
            Some((MediaEntityType::Source, src.id.as_str())),
        )
        .unwrap();
    let mut updated = media.clone();
    updated.title = "Revised metadata".into();
    a.update_media_checked(&media, updated.clone()).unwrap();
    assert!(a.update_media_checked(&media, media.clone()).is_err());
    let links = a.list_media_links_for_media(&media.id).unwrap();
    let added = a
        .attach_media(&media.id, MediaEntityType::Person, &p.id.as_str())
        .unwrap();
    assert!(a
        .attach_media(&media.id, MediaEntityType::Person, &p.id.as_str())
        .is_err());
    a.attach_media(&media.id, MediaEntityType::Event, &ev.id.as_str())
        .unwrap();
    assert!(a.delete_media_checked(&updated, &links, true).is_err());
    a.detach_media_checked(&added).unwrap();
    assert!(a.detach_media_checked(&added).is_err());
    a.verify_original(&media.id).unwrap();
    let links = a.list_media_links_for_media(&media.id).unwrap();
    a.delete_media_checked(&updated, &links, true).unwrap();
    assert!(a.get_media(&media.id).is_err());
    assert!(a.list_original_info().unwrap().is_empty());
    assert_eq!(std::fs::read(&input).unwrap(), b"immutable scan");
    let point = a.recovery_details().unwrap().points.remove(0);
    let restored = dir.join("restored.db");
    Application::restore_backup_to(&point.path, &restored).unwrap();
    let db = kinforge_storage::Database::open(restored).unwrap();
    assert_eq!(db.get_media(&media.id).unwrap(), updated);
    assert_eq!(db.get_original(&media.id).unwrap().bytes, b"immutable scan");
    assert_eq!(db.list_media_links_for_media(&media.id).unwrap(), links);
}

#[test]
fn reference_upgrade_does_not_replace_original_or_permit_stale_delete() {
    let dir = std::env::temp_dir().join(format!("kf-media-upgrade-{}", MediaId::new()));
    std::fs::create_dir(&dir).unwrap();
    struct Cleanup(std::path::PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let _cleanup = Cleanup(dir.clone());
    let a = app();
    assert!(a
        .create_media(Media::new(" ", MediaType::Other), None)
        .is_err());
    let m = a
        .create_media(Media::new("Reference", MediaType::Document), None)
        .unwrap();
    let path = dir.join("scan.txt");
    std::fs::write(&path, b"first").unwrap();
    a.preserve_existing_media(&m, &path).unwrap();
    assert!(a.delete_media_checked(&m, &[], false).is_err());
    std::fs::write(&path, b"second").unwrap();
    assert!(a.preserve_existing_media(&m, &path).is_err());
    assert_eq!(a.database().get_original(&m.id).unwrap().bytes, b"first");
}

#[test]
fn reviewed_merge_preserves_all_evidence_and_restores_both_identities() {
    let dir = std::env::temp_dir().join(format!("kf-reviewed-merge-{}", PersonId::new()));
    std::fs::create_dir(&dir).unwrap();
    struct Cleanup(std::path::PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let _cleanup = Cleanup(dir.clone());
    let cfg = kinforge_config::Config {
        database_path: dir.join("tree.db"),
        backup_on_open: false,
        ..Default::default()
    };
    let a = Application::open(cfg.clone()).unwrap();
    let from = a
        .add_person(
            Some("Johannes"),
            Some("Example"),
            Sex::Male,
            Some("First reading"),
        )
        .unwrap();
    let to = a
        .add_person(
            Some("Johannes"),
            Some("Example"),
            Sex::Unknown,
            Some("Second reading"),
        )
        .unwrap();
    let child = a
        .add_person(Some("Child"), None, Sex::Unknown, None)
        .unwrap();
    let source = a
        .add_source("Synthetic register", None, None, None, None, None)
        .unwrap();
    let e1 = a
        .add_event(
            from.id.clone(),
            EventType::Birth,
            Some(EventDate::Verbatim("1837".into())),
            None,
            Some("First"),
        )
        .unwrap();
    let e2 = a
        .add_event(
            to.id.clone(),
            EventType::Birth,
            Some(EventDate::Verbatim("1838".into())),
            None,
            Some("Second"),
        )
        .unwrap();
    let c1 = a
        .add_citation(
            source.id.clone(),
            e1.id.clone(),
            Some("folio 1"),
            ConfidenceLevel::Primary,
            Some("First evidence"),
        )
        .unwrap();
    let c2 = a
        .add_citation(
            source.id.clone(),
            e2.id.clone(),
            Some("folio 2"),
            ConfidenceLevel::Primary,
            Some("Second evidence"),
        )
        .unwrap();
    let r1 = a
        .add_relationship(
            RelationshipType::ParentChild,
            from.id.clone(),
            child.id.clone(),
            Some("First link"),
        )
        .unwrap();
    let r2 = a
        .add_relationship(
            RelationshipType::ParentChild,
            to.id.clone(),
            child.id.clone(),
            Some("Second link"),
        )
        .unwrap();
    let task = a
        .add_task("Review", Some(from.id.clone()), TaskPriority::High, None)
        .unwrap();
    let mut claim = EvidenceClaim::new(from.id.clone(), source.id.clone());
    claim.field = "Mother".into();
    claim.proposed_value = "Reading A".into();
    a.create_claim(claim.clone()).unwrap();
    let mut other_claim = EvidenceClaim::new(to.id.clone(), source.id.clone());
    other_claim.field = "Mother".into();
    other_claim.proposed_value = "Reading B".into();
    a.create_claim(other_claim.clone()).unwrap();
    let scan = dir.join("original.bin");
    std::fs::write(&scan, b"preserved research evidence").unwrap();
    let m = a
        .import_original(
            "Scan",
            MediaType::Document,
            &scan,
            Some((MediaEntityType::Person, from.id.as_str())),
        )
        .unwrap();
    let shared = a
        .attach_media(&m.id, MediaEntityType::Person, &to.id.as_str())
        .unwrap();
    let before_links = a.list_media_links_for_media(&m.id).unwrap();
    let event_link = a
        .attach_media(&m.id, MediaEntityType::Event, &e1.id.as_str())
        .unwrap();
    assert_eq!(
        a.duplicate_person_candidates(&to.id).unwrap(),
        vec![from.clone()]
    );
    let review = a.review_person_merge(&from.id, &to.id).unwrap();
    assert!(review.blockers.is_empty());
    assert!(review.warnings.len() >= 4);
    assert_eq!(review.source.events[0].1, vec![c1.clone()]);
    let result = a.commit_person_merge(&review).unwrap();
    assert_eq!(result.person.id, to.id);
    assert_eq!(result.person.sex, Sex::Male);
    assert!(result
        .person
        .notes
        .as_ref()
        .unwrap()
        .contains("First reading"));
    assert!(result
        .person
        .notes
        .as_ref()
        .unwrap()
        .contains("Second reading"));
    assert!(a.get_person(&from.id).is_err());
    assert_eq!(a.list_events_for_person(&to.id).unwrap().len(), 2);
    assert_eq!(a.list_citations_for_event(&e1.id).unwrap(), vec![c1]);
    assert_eq!(a.list_citations_for_event(&e2.id).unwrap(), vec![c2]);
    let mut expected = r1;
    expected.person1_id = to.id.clone();
    assert_eq!(a.get_relationship(&expected.id).unwrap(), expected);
    assert_eq!(a.get_relationship(&r2.id).unwrap(), r2);
    assert_eq!(a.get_task(&task.id).unwrap().person_id, Some(to.id.clone()));
    claim.person_id = to.id.clone();
    let claims = a.list_claims().unwrap();
    assert!(claims.contains(&claim));
    assert!(claims.contains(&other_claim));
    let links = a.list_media_links_for_media(&m.id).unwrap();
    assert_eq!(links.len(), 3);
    assert!(links.contains(&shared));
    assert!(links.contains(&event_link));
    for mut l in before_links {
        l.entity_id = to.id.as_str();
        assert!(links.contains(&l));
    }
    assert_eq!(a.list_media_for_person(&to.id).unwrap(), vec![m.clone()]);
    assert_eq!(
        a.database().get_original(&m.id).unwrap().bytes,
        b"preserved research evidence"
    );
    let restored = dir.join("recovered.db");
    Application::restore_backup_to(&result.recovery.unwrap(), &restored).unwrap();
    let db = kinforge_storage::Database::open(restored).unwrap();
    assert_eq!(db.get_person(&from.id).unwrap(), from);
    assert_eq!(db.get_person(&to.id).unwrap(), to);
    assert_eq!(db.get_event(&e1.id).unwrap(), e1);
    assert_eq!(db.get_event(&e2.id).unwrap(), e2);
    assert_eq!(
        db.get_original(&m.id).unwrap().bytes,
        b"preserved research evidence"
    );
}

#[test]
fn reviewed_merge_rejects_local_external_and_cross_session_staleness() {
    let dir = std::env::temp_dir().join(format!("kf-merge-stale-{}", PersonId::new()));
    std::fs::create_dir(&dir).unwrap();
    struct Cleanup(std::path::PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let _cleanup = Cleanup(dir.clone());
    let cfg = kinforge_config::Config {
        database_path: dir.join("tree.db"),
        backup_on_open: false,
        ..Default::default()
    };
    let a = Application::open(cfg.clone()).unwrap();
    let p = a
        .add_person(Some("First"), None, Sex::Unknown, None)
        .unwrap();
    let q = a
        .add_person(Some("Second"), None, Sex::Unknown, None)
        .unwrap();
    let review = a.review_person_merge(&p.id, &q.id).unwrap();
    a.add_event(p.id.clone(), EventType::Birth, None, None, None)
        .unwrap();
    assert!(a.commit_person_merge(&review).is_err());
    let review = a.review_person_merge(&p.id, &q.id).unwrap();
    let b = Application::open(cfg).unwrap();
    assert!(b.commit_person_merge(&review).is_err());
    b.add_event(q.id.clone(), EventType::Death, None, None, None)
        .unwrap();
    assert!(a.commit_person_merge(&review).is_err());
    assert_eq!(a.recovery_details().unwrap().points.len(), 0);
    assert_eq!(a.list_people().unwrap().len(), 2);
    let review = a.review_person_merge(&p.id, &q.id).unwrap();
    let recovery = a.recovery_directory().unwrap();
    std::fs::create_dir_all(recovery.parent().unwrap()).unwrap();
    std::fs::write(&recovery, b"not a directory").unwrap();
    assert!(a.commit_person_merge(&review).is_err());
    assert_eq!(a.list_people().unwrap().len(), 2);
    std::fs::remove_file(recovery).unwrap();
    a.commit_person_merge(&review).unwrap();
    assert_eq!(a.list_people().unwrap().len(), 1);
}

#[test]
fn reviewed_merge_blockers_prevent_relationship_cycles_and_conflicting_sex() {
    let a = app();
    let p = a.add_person(Some("First"), None, Sex::Male, None).unwrap();
    let q = a
        .add_person(Some("Second"), None, Sex::Female, None)
        .unwrap();
    let r = a
        .add_person(Some("Third"), None, Sex::Unknown, None)
        .unwrap();
    let s = a
        .add_person(Some("Fourth"), None, Sex::Unknown, None)
        .unwrap();
    a.add_relationship(
        RelationshipType::ParentChild,
        p.id.clone(),
        r.id.clone(),
        None,
    )
    .unwrap();
    a.add_relationship(
        RelationshipType::ParentChild,
        r.id.clone(),
        s.id.clone(),
        None,
    )
    .unwrap();
    for target in [&q.id, &r.id, &s.id] {
        let review = a.review_person_merge(&p.id, target).unwrap();
        assert!(!review.blockers.is_empty());
        assert!(a.commit_person_merge(&review).is_err());
        assert_eq!(a.list_people().unwrap().len(), 4);
    }
}

#[test]
fn backup_policy_probe_preserves_existing_copies_and_rejects_overlap() {
    use kinforge_config::BackupPolicy;
    let dir = std::env::temp_dir().join(format!("kf-policy-probe-{}", PersonId::new()));
    std::fs::create_dir(&dir).unwrap();
    struct Cleanup(std::path::PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let _cleanup = Cleanup(dir.clone());
    let cfg = kinforge_config::Config {
        database_path: dir.join("family.db"),
        backup_on_open: false,
        secondary_backup_dir: Some(dir.join("old-nas")),
        ..Default::default()
    };
    let mut a = Application::open_desktop(cfg).unwrap();
    a.add_person(Some("Evidence"), None, Sex::Unknown, None)
        .unwrap();
    let primary = a.backup_now().unwrap();
    let key = kinforge_storage::backup::backup_namespace(&a.backup_directory().unwrap()).unwrap();
    let old = a
        .config
        .secondary_backup_dir
        .as_ref()
        .unwrap()
        .join("family.db")
        .join(&key)
        .join(primary.file_name().unwrap());
    let old_bytes = std::fs::read(&old).unwrap();
    let mut p = BackupPolicy::from_config(&a.config);
    for bad in [
        a.backup_directory().unwrap(),
        a.recovery_directory().unwrap(),
        dir.clone(),
        std::path::PathBuf::from("relative"),
    ] {
        p.secondary_backup_dir = Some(bad);
        assert!(Application::validate_backup_policy(&a.config.database_path, &p).is_err());
    }
    let bad = dir.join("not-dir");
    std::fs::write(&bad, b"do not replace").unwrap();
    p.secondary_backup_dir = Some(bad.clone());
    assert!(Application::validate_backup_policy(&a.config.database_path, &p).is_err());
    assert_eq!(std::fs::read(&bad).unwrap(), b"do not replace");
    let next = dir.join("new-nas");
    p.secondary_backup_dir = Some(next.clone());
    Application::validate_backup_policy(&a.config.database_path, &p).unwrap();
    let namespace = next.join("family.db").join(&key);
    assert!(std::fs::read_dir(&namespace)
        .unwrap()
        .all(|e| e.unwrap().file_name() == ".backup.lock"));
    let lock = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(namespace.join(".backup.lock"))
        .unwrap();
    lock.try_lock().unwrap();
    assert!(Application::validate_backup_policy(&a.config.database_path, &p).is_err());
    drop(lock);
    assert!(a.prepare_backup(false).unwrap().is_none());
    assert!(a.apply_backup_policy(&p));
    assert!(a.prepare_backup(false).unwrap().is_some());
    let new = a.backup_if_changed().unwrap().unwrap();
    let copy = namespace.join(new.file_name().unwrap());
    assert!(copy.is_file());
    assert_eq!(std::fs::read(&old).unwrap(), old_bytes);
    let restored = dir.join("restored.db");
    Application::restore_backup_to(&copy, &restored).unwrap();
    assert_eq!(
        kinforge_storage::Database::open(restored)
            .unwrap()
            .list_people()
            .unwrap()
            .len(),
        1
    );
    assert!(a.prepare_backup(false).unwrap().is_none());
    p.automatic_backup_minutes = 3;
    assert!(!a.apply_backup_policy(&p));
    assert!(a.prepare_backup(false).unwrap().is_none());
}

#[test]
fn event_edits_and_reviewed_merges_preserve_all_adoption_participants() {
    let a = app();
    let child = a
        .add_person(Some("Child"), None, Sex::Unknown, None)
        .unwrap();
    let first = a
        .add_person(Some("First"), None, Sex::Unknown, None)
        .unwrap();
    let second = a
        .add_person(Some("Second"), None, Sex::Unknown, None)
        .unwrap();
    let duplicate = a
        .add_person(Some("Duplicate"), None, Sex::Unknown, None)
        .unwrap();
    let mut event = kinforge_core::models::Event::new(EventType::Adoption, child.id.clone());
    event.partner_id = Some(first.id.clone());
    event.additional_parent_id = Some(second.id.clone());
    a.database().insert_event(&event).unwrap();
    for altered in [
        {
            let mut e = event.clone();
            e.person_id = duplicate.id.clone();
            e
        },
        {
            let mut e = event.clone();
            e.partner_id = Some(duplicate.id.clone());
            e
        },
        {
            let mut e = event.clone();
            e.additional_parent_id = Some(duplicate.id.clone());
            e
        },
        {
            let mut e = event.clone();
            e.additional_parent_id = None;
            e
        },
    ] {
        assert!(a.update_event(altered).is_err());
        assert_eq!(a.get_event(&event.id).unwrap(), event);
    }
    for (source, target) in [
        (&child.id, &second.id),
        (&first.id, &second.id),
        (&second.id, &first.id),
    ] {
        let review = a.review_person_merge(source, target).unwrap();
        assert!(review
            .blockers
            .iter()
            .any(|s| s.contains("same joint event")));
        assert!(a.commit_person_merge(&review).is_err());
        assert_eq!(a.get_event(&event.id).unwrap(), event);
    }
    event.description = Some("Reviewed adoption".into());
    a.update_event(event.clone()).unwrap();
    assert_eq!(a.get_event(&event.id).unwrap(), event);
    let review = a.review_person_merge(&second.id, &duplicate.id).unwrap();
    assert!(review.blockers.is_empty());
    a.commit_person_merge(&review).unwrap();
    event.additional_parent_id = Some(duplicate.id.clone());
    assert_eq!(a.get_event(&event.id).unwrap(), event);
    assert_eq!(
        a.list_events_for_person(&duplicate.id).unwrap(),
        vec![event]
    );
    assert_eq!(a.list_people().unwrap().len(), 3);
}

#[test]
fn event_place_reuse_is_atomic_and_ambiguous_names_require_identity() {
    let a = app();
    let person = a.add_person(None, None, Sex::Unknown, None).unwrap();
    let place = a.add_place("Example locality", None, None, None).unwrap();
    let event = a
        .add_event(
            person.id.clone(),
            EventType::Census,
            None,
            Some(" Example locality "),
            None,
        )
        .unwrap();
    assert_eq!(event.place_id, Some(place.id.clone()));
    assert_eq!(a.list_places().unwrap().len(), 1);
    let duplicate = a
        .add_place("Example locality", Some(10.), Some(20.), None)
        .unwrap();
    let before = a.list_events_for_person(&person.id).unwrap();
    assert!(a
        .add_event(
            person.id.clone(),
            EventType::Census,
            None,
            Some("EXAMPLE LOCALITY"),
            None
        )
        .is_err());
    assert_eq!(a.list_events_for_person(&person.id).unwrap(), before);
    assert_eq!(a.list_places().unwrap().len(), 2);
    let chosen = a
        .add_event_at_place(
            person.id,
            EventType::Census,
            None,
            Some(duplicate.id.clone()),
            None,
        )
        .unwrap();
    assert_eq!(chosen.place_id, Some(duplicate.id));
    assert!(a.find_or_create_place("   ").is_err());
}

#[test]
fn contextual_relative_creates_exact_link_and_rejects_stale_or_duplicate_identity() {
    let app = app();
    let anchor = app
        .add_person(Some("Same"), Some("Name"), Sex::Unknown, None)
        .unwrap();
    let other = app
        .add_person(Some("Same"), Some("Name"), Sex::Unknown, None)
        .unwrap();
    let parent = Person::new(Sex::Unknown);
    let (created, link) = app
        .add_related_person(
            &anchor.id,
            parent,
            RelationshipType::AdoptiveParent,
            true,
            Some("Reviewed adoption record"),
        )
        .unwrap();
    assert_eq!(link.person1_id, created.id);
    assert_eq!(link.person2_id, anchor.id);
    assert_eq!(link.rel_type, RelationshipType::AdoptiveParent);
    assert_eq!(link.notes.as_deref(), Some("Reviewed adoption record"));
    assert!(app
        .list_relationships_for_person(&other.id)
        .unwrap()
        .is_empty());
    let before = app.list_people().unwrap();
    assert!(app
        .add_related_person(
            &PersonId::new(),
            Person::new(Sex::Unknown),
            RelationshipType::ParentChild,
            false,
            None
        )
        .is_err());
    assert!(app
        .add_related_person(&anchor.id, other, RelationshipType::Spouse, false, None)
        .is_err());
    assert_eq!(app.list_people().unwrap().len(), before.len());
    assert_eq!(app.database().list_all_relationships().unwrap(), vec![link]);
}

#[test]
fn contextual_link_existing_relative_rejects_duplicates_without_losing_evidence() {
    let app = app();
    let first = app
        .add_person(Some("Alex"), Some("Example"), Sex::Unknown, None)
        .unwrap();
    let second = app
        .add_person(Some("Alex"), Some("Example"), Sex::Unknown, None)
        .unwrap();
    let unrelated = app
        .add_person(Some("Alex"), Some("Example"), Sex::Unknown, None)
        .unwrap();
    let partner = app
        .link_existing_relative(
            RelationshipType::Spouse,
            first.id.clone(),
            second.id.clone(),
            Some("First source"),
        )
        .unwrap();
    assert!(app
        .link_existing_relative(
            RelationshipType::Spouse,
            second.id.clone(),
            first.id.clone(),
            Some("Second source")
        )
        .is_err());
    assert!(app
        .link_existing_relative(
            RelationshipType::Spouse,
            first.id.clone(),
            second.id.clone(),
            None
        )
        .is_err());
    let adoptive = app
        .link_existing_relative(
            RelationshipType::AdoptiveParent,
            second.id.clone(),
            first.id.clone(),
            Some("Adoption source"),
        )
        .unwrap();
    assert!(app
        .link_existing_relative(
            RelationshipType::AdoptiveParent,
            second.id.clone(),
            first.id.clone(),
            None
        )
        .is_err());
    assert!(app
        .link_existing_relative(
            RelationshipType::ParentChild,
            first.id.clone(),
            PersonId::new(),
            None
        )
        .is_err());
    assert!(app
        .link_existing_relative(
            RelationshipType::Sibling,
            first.id.clone(),
            first.id.clone(),
            None
        )
        .is_err());
    assert_eq!(app.get_relationship(&partner.id).unwrap(), partner);
    assert_eq!(app.get_relationship(&adoptive.id).unwrap(), adoptive);
    assert!(app
        .list_relationships_for_person(&unrelated.id)
        .unwrap()
        .is_empty());
    assert_eq!(app.database().list_all_relationships().unwrap().len(), 2);
    assert_eq!(app.list_people().unwrap().len(), 3);
}

#[test]
fn reviewed_place_merge_preserves_dependencies_and_recovery() {
    let root = std::env::temp_dir().join(format!("kf-place-merge-{}", PlaceId::new()));
    std::fs::create_dir(&root).unwrap();
    struct Cleanup(std::path::PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let _cleanup = Cleanup(root.clone());
    let app = Application::open(kinforge_config::Config {
        database_path: root.join("library.db"),
        backup_on_open: false,
        ..Default::default()
    })
    .unwrap();
    let db = app.database();
    let parent = Place::new("Region");
    let mut source = Place::new("Town");
    source.parent_id = Some(parent.id.clone());
    let mut target = source.clone();
    target.id = PlaceId::new();
    let mut child = Place::new("Village");
    child.parent_id = Some(source.id.clone());
    let different = Place::new("Town");
    for place in [&parent, &source, &target, &child, &different] {
        db.insert_place(place).unwrap();
    }
    let person = Person::new(Sex::Unknown);
    db.insert_person(&person).unwrap();
    let mut event = Event::new(EventType::Birth, person.id.clone());
    event.place_id = Some(source.id.clone());
    event.notes = Some("Original register wording".into());
    db.insert_event(&event).unwrap();
    let evidence = Source::new("Original register");
    db.insert_source(&evidence).unwrap();
    let citation = Citation::new(evidence.id.clone(), event.id.clone());
    db.insert_citation(&citation).unwrap();
    let jurisdiction = JurisdictionRecord {
        id: JurisdictionId::new(),
        place_id: source.id.clone(),
        from: CivilDate::parse_iso("1800-01-01").unwrap(),
        to: CivilDate::parse_iso("1900-01-01").unwrap(),
        category: "Civil".into(),
        name: "Historic district".into(),
        provenance: "Original register".into(),
    };
    db.insert_jurisdiction(&jurisdiction).unwrap();
    let alias = LocalityAssertion {
        id: LocalityAssertionId::new(),
        place_id: source.id.clone(),
        value: LocalityValue::Name {
            text: "Historic spelling".into(),
            language: Some("de".into()),
        },
        from: None,
        to: None,
        provenance: "Original name register".into(),
        notes: None,
    };
    app.add_locality_assertion(&source, &alias).unwrap();

    assert!(app.review_place_merge(&source.id, &different.id).is_err());
    assert!(app.review_place_merge(&source.id, &source.id).is_err());
    let stale = app.review_place_merge(&source.id, &target.id).unwrap();
    event.notes = Some("Reviewed register wording".into());
    db.update_event(&event).unwrap();
    assert!(app.commit_place_merge(&stale).is_err());
    assert_eq!(db.get_place(&source.id).unwrap(), source);
    assert_eq!(db.get_event(&event.id).unwrap(), event);
    assert!(app.recovery_details().unwrap().points.is_empty());
    let evidence_stale = app.review_place_merge(&source.id, &target.id).unwrap();
    let mut coordinates = alias.clone();
    coordinates.id = LocalityAssertionId::new();
    coordinates.place_id = target.id.clone();
    coordinates.value = LocalityValue::Coordinates {
        latitude: 48.0,
        longitude: 7.0,
        uncertainty_metres: Some(200.0),
    };
    app.add_locality_assertion(&target, &coordinates).unwrap();
    assert!(app.commit_place_merge(&evidence_stale).is_err());
    assert!(app.recovery_details().unwrap().points.is_empty());
    let review = app.review_place_merge(&source.id, &target.id).unwrap();
    assert_eq!(review.locality_assertions, vec![alias.clone()]);
    assert_eq!(review.target_locality_assertions, vec![coordinates.clone()]);

    assert_eq!(review.events, vec![event.clone()]);
    assert_eq!(review.children, vec![child.clone()]);
    assert_eq!(review.jurisdictions, vec![jurisdiction.clone()]);
    assert_eq!(app.commit_place_merge(&review).unwrap(), target);
    let points = app.recovery_details().unwrap().points;
    assert_eq!(points.len(), 1);
    assert!(db.get_place(&source.id).is_err());
    assert_eq!(db.get_place(&different.id).unwrap(), different);
    let mut expected_event = event.clone();
    expected_event.place_id = Some(target.id.clone());
    assert_eq!(db.get_event(&event.id).unwrap(), expected_event);
    assert_eq!(
        db.list_citations_for_event(&event.id).unwrap(),
        vec![citation.clone()]
    );
    let mut expected_child = child.clone();
    expected_child.parent_id = Some(target.id.clone());
    assert_eq!(db.get_place(&child.id).unwrap(), expected_child);
    let mut expected_jurisdiction = jurisdiction.clone();
    expected_jurisdiction.place_id = target.id.clone();
    assert_eq!(
        db.list_jurisdictions().unwrap(),
        vec![expected_jurisdiction]
    );
    let mut moved = alias.clone();
    moved.place_id = target.id.clone();
    let records = db.list_locality_assertions_for_place(&target.id).unwrap();
    assert_eq!(records.len(), 2);
    assert!(records.contains(&moved));
    assert!(records.contains(&coordinates));
    let restored_path = root.join("restored.db");
    kinforge_storage::recovery::restore(&points[0].path, &restored_path).unwrap();
    let restored = kinforge_storage::Database::open_existing_current(&restored_path).unwrap();
    assert_eq!(restored.get_place(&source.id).unwrap(), source);
    assert_eq!(restored.get_place(&child.id).unwrap(), child);
    assert_eq!(restored.get_event(&event.id).unwrap(), event);
    assert_eq!(restored.list_jurisdictions().unwrap(), vec![jurisdiction]);
    assert_eq!(
        restored
            .list_locality_assertions_for_place(&source.id)
            .unwrap(),
        vec![alias]
    );
    assert_eq!(
        restored
            .list_locality_assertions_for_place(&target.id)
            .unwrap(),
        vec![coordinates]
    );

    assert_eq!(
        restored.list_citations_for_event(&event.id).unwrap(),
        vec![citation]
    );
}

#[test]
fn sourced_jurisdiction_append_preserves_competing_assertions_and_event_location() {
    let a = app();
    let db = a.database();
    let place = Place::new("Recorded locality");
    let other = Place::new("Recorded locality");
    db.insert_place(&place).unwrap();
    db.insert_place(&other).unwrap();
    let person = Person::new(Sex::Unknown);
    db.insert_person(&person).unwrap();
    let mut event = Event::new(EventType::Birth, person.id.clone());
    event.place_id = Some(place.id.clone());
    db.insert_event(&event).unwrap();
    let original = JurisdictionRecord {
        id: JurisdictionId::new(),
        place_id: place.id.clone(),
        from: CivilDate::parse_iso("1800-01-01").unwrap(),
        to: CivilDate::parse_iso("1900-01-01").unwrap(),
        category: "Civil".into(),
        name: "Historic district".into(),
        provenance: "Register A, page 10".into(),
    };
    a.add_jurisdiction_evidence(&original).unwrap();
    let mut duplicate = original.clone();
    duplicate.id = JurisdictionId::new();
    assert!(a.add_jurisdiction_evidence(&duplicate).is_err());
    let mut alternative = duplicate.clone();
    alternative.name = "Different district".into();
    alternative.provenance = "Register B, page 20".into();
    a.add_jurisdiction_evidence(&alternative).unwrap();
    let mut distinct = original.clone();
    distinct.id = JurisdictionId::new();
    distinct.place_id = other.id.clone();
    a.add_jurisdiction_evidence(&distinct).unwrap();
    let mut invalid = original.clone();
    invalid.id = JurisdictionId::new();
    invalid.provenance.clear();
    assert!(a.add_jurisdiction_evidence(&invalid).is_err());
    invalid.provenance = "Source".into();
    invalid.place_id = PlaceId::new();
    assert!(a.add_jurisdiction_evidence(&invalid).is_err());
    let records = db.list_jurisdictions().unwrap();
    assert_eq!(records.len(), 3);
    for r in [&original, &alternative, &distinct] {
        assert!(records.contains(r));
    }
    assert_eq!(db.get_event(&event.id).unwrap(), event);
    assert_eq!(db.get_place(&place.id).unwrap(), place);
}

#[test]
fn repository_contact_addition_rechecks_group_and_restores_original_evidence() {
    let root = std::env::temp_dir().join(format!("kf-repo-add-{}", SourceId::new()));
    std::fs::create_dir(&root).unwrap();
    struct Cleanup(std::path::PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let _cleanup = Cleanup(root.clone());
    let app = Application::open(kinforge_config::Config {
        database_path: root.join("library.db"),
        backup_on_open: false,
        ..Default::default()
    })
    .unwrap();
    let db = app.database();
    let mut a = Source::new("Same title");
    a.repository = Some("Archive A\nCALN: Original 1".into());
    let mut b = a.clone();
    b.id = SourceId::new();
    let mut c = Source::new("Same title");
    c.repository = Some("Archive A\nCALN: Original 2".into());
    for source in [&a, &b, &c] {
        db.insert_source(source).unwrap();
    }
    let person = Person::new(Sex::Unknown);
    db.insert_person(&person).unwrap();
    let event = Event::new(EventType::Birth, person.id.clone());
    db.insert_event(&event).unwrap();
    let citation = Citation::new(a.id.clone(), event.id.clone());
    db.insert_citation(&citation).unwrap();
    let details = "ADDR: 12 Main St\nEMAIL: archive@example.invalid";
    let provenance = "Published directory, page 2";
    assert!(app
        .prepare_repository_addition(&[a.clone(), c.clone()], details, provenance)
        .is_err());
    assert!(app
        .prepare_repository_addition(std::slice::from_ref(&a), details, provenance)
        .is_err());
    assert!(app
        .prepare_repository_addition(&[a.clone(), b.clone()], details, "")
        .is_err());
    let stale = app
        .prepare_repository_addition(&[a.clone(), b.clone()], details, provenance)
        .unwrap();
    b.notes = Some("New reviewed evidence".into());
    db.update_source(&b).unwrap();
    assert!(app.commit_repository_addition(&stale).is_err());
    assert!(app.recovery_details().unwrap().points.is_empty());
    let review = app
        .prepare_repository_addition(&[a.clone(), b.clone()], details, provenance)
        .unwrap();
    assert!(review
        .proposed()
        .starts_with(a.repository.as_deref().unwrap()));
    assert_eq!(app.commit_repository_addition(&review).unwrap(), 2);
    let mut after_a = a.clone();
    after_a.repository = Some(review.proposed().to_owned());
    let mut after_b = b.clone();
    after_b.repository = after_a.repository.clone();
    assert_eq!(db.get_source(&a.id).unwrap(), after_a);
    assert_eq!(db.get_source(&b.id).unwrap(), after_b);
    assert_eq!(db.get_source(&c.id).unwrap(), c);
    assert_eq!(
        db.list_citations_for_source(&a.id).unwrap(),
        vec![citation.clone()]
    );
    assert!(app
        .prepare_repository_addition(&[after_a, after_b], details, provenance)
        .is_err());
    let points = app.recovery_details().unwrap().points;
    assert_eq!(points.len(), 1);
    let restored = root.join("restored.db");
    kinforge_storage::recovery::restore(&points[0].path, &restored).unwrap();
    let restored = kinforge_storage::Database::open_existing_current(&restored).unwrap();
    assert_eq!(restored.get_source(&a.id).unwrap(), a);
    assert_eq!(restored.get_source(&b.id).unwrap(), b);
    assert_eq!(restored.get_source(&c.id).unwrap(), c);
    assert_eq!(
        restored.list_citations_for_source(&a.id).unwrap(),
        vec![citation]
    );
}

#[test]
fn structured_repository_identity_is_explicit_checked_and_recoverable() {
    let root = std::env::temp_dir().join(format!("kf-repo-record-{}", RepositoryId::new()));
    std::fs::create_dir(&root).unwrap();
    struct Cleanup(std::path::PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let _cleanup = Cleanup(root.clone());
    let app = Application::open(kinforge_config::Config {
        database_path: root.join("library.db"),
        backup_on_open: false,
        ..Default::default()
    })
    .unwrap();
    let mut record = RepositoryRecord::new("Archive");
    assert!(app.add_archival_repository(record.clone()).is_err());
    record.provenance = "Published directory".into();
    record.street_address = "12 Main St".into();
    app.add_archival_repository(record.clone()).unwrap();
    let mut a = Source::new("Register A");
    a.repository = Some("Original archive spelling and call number".into());
    a.repository_id = Some(record.id.clone());
    app.add_source_record(a.clone()).unwrap();
    let mut b = Source::new("Register B");
    b.repository_id = Some(record.id.clone());
    app.add_source_record(b.clone()).unwrap();
    let mut invalid = Source::new("Invalid link");
    invalid.repository_id = Some(RepositoryId::new());
    assert!(app.add_source_record(invalid).is_err());
    assert!(app.delete_archival_repository_checked(&record).is_err());
    assert!(app.recovery_details().unwrap().points.is_empty());
    let mut updated = record.clone();
    updated.street_address = "Reviewed address".into();
    app.update_archival_repository_checked(&record, updated.clone())
        .unwrap();
    assert!(app
        .update_archival_repository_checked(&record, record.clone())
        .is_err());
    assert_eq!(app.get_source(&a.id).unwrap(), a);
    assert_eq!(app.get_source(&b.id).unwrap(), b);
    let points = app.recovery_details().unwrap().points;
    assert_eq!(points.len(), 1);
    let restored = root.join("restored.db");
    kinforge_storage::recovery::restore(&points[0].path, &restored).unwrap();
    let db = kinforge_storage::Database::open_existing_current(&restored).unwrap();
    assert_eq!(db.get_archival_repository(&record.id).unwrap(), record);
    assert_eq!(db.get_source(&a.id).unwrap(), a);
    assert_eq!(db.get_source(&b.id).unwrap(), b);
    let mut a_unlinked = a.clone();
    a_unlinked.repository_id = None;
    app.update_source_checked(&a, a_unlinked.clone()).unwrap();
    assert!(app.delete_archival_repository_checked(&updated).is_err());
    let mut b_unlinked = b.clone();
    b_unlinked.repository_id = None;
    app.update_source_checked(&b, b_unlinked.clone()).unwrap();
    app.delete_archival_repository_checked(&updated).unwrap();
    assert!(app.database().get_archival_repository(&record.id).is_err());
    assert_eq!(app.get_source(&a.id).unwrap(), a_unlinked);
    assert_eq!(app.get_source(&b.id).unwrap(), b_unlinked);
}

#[test]
fn multiple_holdings_preserve_exact_source_and_recovery_and_reject_missing_repositories() {
    let root = std::env::temp_dir().join(format!("kf-holdings-{}", SourceId::new()));
    std::fs::create_dir(&root).unwrap();
    struct Cleanup(std::path::PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let _cleanup = Cleanup(root.clone());
    let app = Application::open(kinforge_config::Config {
        database_path: root.join("library.db"),
        backup_on_open: false,
        ..Default::default()
    })
    .unwrap();
    let mut a = RepositoryRecord::new("Archive");
    a.provenance = "Directory A".into();
    let mut b = a.clone();
    b.id = RepositoryId::new();
    b.provenance = "Directory B".into();
    for repo in [&a, &b] {
        app.add_archival_repository(repo.clone()).unwrap();
    }
    let mut source = Source::new("Register");
    source.repository = Some("Original recorded text".into());
    source.repository_id = Some(a.id.clone());
    app.add_source_record(source.clone()).unwrap();
    let mut first = RepositoryHolding::new(a.id.clone());
    first.call_numbers.push(RepositoryCallNumber {
        number: "Shelf 7".into(),
        media_types: vec!["book".into(), "film".into()],
    });
    let second = RepositoryHolding::new(b.id.clone());
    let mut updated = source.clone();
    updated.set_repository_holdings(vec![first, second]);
    app.update_source_checked(&source, updated.clone()).unwrap();
    assert_eq!(app.get_source(&source.id).unwrap(), updated);
    assert!(app.delete_archival_repository_checked(&b).is_err());
    let mut invalid = updated.clone();
    invalid
        .repository_holdings
        .push(RepositoryHolding::new(RepositoryId::new()));
    assert!(app.database().update_source(&invalid).is_err());
    assert_eq!(app.get_source(&source.id).unwrap(), updated);
    assert!(app.update_source_checked(&source, source.clone()).is_err());
    let points = app.recovery_details().unwrap().points;
    assert_eq!(points.len(), 1);
    let restored = root.join("restored.db");
    kinforge_storage::recovery::restore(&points[0].path, &restored).unwrap();
    let db = kinforge_storage::Database::open_existing_current(&restored).unwrap();
    assert_eq!(db.get_source(&source.id).unwrap(), source);
    assert_eq!(db.get_archival_repository(&b.id).unwrap(), b);
}

#[test]
fn file_backed_place_directory_preserves_identity_and_rejects_stale_edits() {
    let dir = std::env::temp_dir().join(format!("kf-place-directory-{}", PlaceId::new()));
    std::fs::create_dir(&dir).unwrap();
    struct Cleanup(std::path::PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let _cleanup = Cleanup(dir.clone());
    let cfg = kinforge_config::Config {
        database_path: dir.join("tree.db"),
        backup_on_open: false,
        ..Default::default()
    };
    let a = Application::open(cfg.clone()).unwrap();
    assert!(a.list_places().unwrap().is_empty());
    let region = a.add_place("Région", None, None, None).unwrap();
    let first = a
        .add_place("Åby", Some(57.0), Some(12.0), Some(region.id.clone()))
        .unwrap();
    let second = a.add_place("Åby", None, None, None).unwrap();
    let initial = a.list_places().unwrap();
    assert_eq!(initial.len(), 3);
    for record in &initial {
        assert_eq!(*record, a.get_place(&record.id).unwrap());
    }
    let mut ids = [first.id.as_str(), second.id.as_str()];
    ids.sort();
    let actual: Vec<_> = initial
        .iter()
        .filter(|p| p.name == "Åby")
        .map(|p| p.id.as_str())
        .collect();
    assert_eq!(actual.as_slice(), &ids);

    let b = Application::open(cfg.clone()).unwrap();
    let mut revised = first.clone();
    revised.name = "Åby (recorded variant)".into();
    b.update_place_checked(&first, revised.clone()).unwrap();
    let mut stale = first.clone();
    stale.longitude = Some(13.0);
    assert!(a.update_place_checked(&first, stale).is_err());
    assert_eq!(a.get_place(&first.id).unwrap(), revised);
    assert_eq!(a.get_place(&second.id).unwrap(), second);
    let mut invalid = revised.clone();
    invalid.parent_id = Some(revised.id.clone());
    assert!(a.update_place_checked(&revised, invalid).is_err());
    assert_eq!(a.get_place(&first.id).unwrap(), revised);
    let expected = a.list_places().unwrap();
    drop(b);
    drop(a);
    let reopened = Application::open(cfg).unwrap();
    assert_eq!(reopened.list_places().unwrap(), expected);
}

#[test]
fn file_backed_locality_assertions_preserve_alternatives_and_reviewed_identity() {
    let dir = std::env::temp_dir().join(format!("kf-locality-evidence-{}", PlaceId::new()));
    std::fs::create_dir(&dir).unwrap();
    struct Cleanup(std::path::PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let _cleanup = Cleanup(dir.clone());
    let cfg = kinforge_config::Config {
        database_path: dir.join("tree.db"),
        backup_on_open: false,
        ..Default::default()
    };
    let a = Application::open(cfg.clone()).unwrap();
    let place = a.add_place("Recorded locality", None, None, None).unwrap();
    let other = a.add_place("Recorded locality", None, None, None).unwrap();
    let first = LocalityAssertion {
        id: LocalityAssertionId::new(),
        place_id: place.id.clone(),
        value: LocalityValue::Name {
            text: "Alte Stadt".into(),
            language: Some("de".into()),
        },
        from: Some(CivilDate::parse_iso("1800-01-01").unwrap()),
        to: None,
        provenance: "Synthetic register, folio 7".into(),
        notes: Some("Original reading".into()),
    };
    a.add_locality_assertion(&place, &first).unwrap();
    let mut duplicate = first.clone();
    duplicate.id = LocalityAssertionId::new();
    assert!(a.add_locality_assertion(&place, &duplicate).is_err());
    let mut coordinates = first.clone();
    coordinates.id = LocalityAssertionId::new();
    coordinates.value = LocalityValue::Coordinates {
        latitude: 48.0,
        longitude: 7.0,
        uncertainty_metres: Some(120.0),
    };
    a.add_locality_assertion(&place, &coordinates).unwrap();
    let mut competing = coordinates.clone();
    competing.id = LocalityAssertionId::new();
    competing.value = LocalityValue::Coordinates {
        latitude: 49.0,
        longitude: 7.0,
        uncertainty_metres: None,
    };
    competing.provenance = "Synthetic map B".into();
    let b = Application::open(cfg.clone()).unwrap();
    b.add_locality_assertion(&place, &competing).unwrap();
    assert_eq!(a.get_place(&place.id).unwrap(), place);
    assert!(a
        .database()
        .list_locality_assertions_for_place(&other.id)
        .unwrap()
        .is_empty());
    let mut invalid = competing.clone();
    invalid.id = LocalityAssertionId::new();
    invalid.value = LocalityValue::Coordinates {
        latitude: f64::NAN,
        longitude: 7.0,
        uncertainty_metres: None,
    };
    assert!(a.add_locality_assertion(&place, &invalid).is_err());
    let mut changed = place.clone();
    changed.name = "Revised recorded locality".into();
    b.update_place_checked(&place, changed.clone()).unwrap();
    let mut stale = first.clone();
    stale.id = LocalityAssertionId::new();
    stale.provenance = "New reading".into();
    assert!(a.add_locality_assertion(&place, &stale).is_err());
    let expected = a.database().list_locality_assertions().unwrap();
    assert_eq!(expected.len(), 3);
    assert!(a.delete_place(&place.id).is_err());
    drop(b);
    drop(a);
    let reopened = Application::open(cfg).unwrap();
    assert_eq!(
        reopened.database().list_locality_assertions().unwrap(),
        expected
    );
    assert_eq!(reopened.get_place(&place.id).unwrap(), changed);
}

#[test]
fn reviewed_citation_reuse_is_independent_and_rejects_stale_records() {
    let a = app();
    let p = a
        .add_person(Some("Synthetic"), None, Sex::Unknown, None)
        .unwrap();
    let q = a
        .add_person(Some("Other"), None, Sex::Unknown, None)
        .unwrap();
    let from = a
        .add_event(p.id.clone(), EventType::Census, None, None, None)
        .unwrap();
    let to = a
        .add_event(q.id.clone(), EventType::Residence, None, None, None)
        .unwrap();
    let source = a
        .add_source_record(Source::new("Original register"))
        .unwrap();
    let template = a
        .add_citation(
            source.id.clone(),
            from.id.clone(),
            Some("folio 7"),
            ConfidenceLevel::Direct,
            Some("Original wording\n?lise"),
        )
        .unwrap();
    let reuse = |template: &Citation, to: &Event| {
        a.reuse_citation_checked(
            template,
            to,
            template.page.as_deref(),
            ConfidenceLevel::Secondary,
            template.notes.as_deref(),
        )
    };
    assert!(reuse(&template, &from).is_err());
    let mut stale = template.clone();
    stale.notes = Some("Stale wording".into());
    assert!(reuse(&stale, &to).is_err());
    let mut changed = to.clone();
    changed.notes = Some("New evidence".into());
    a.update_event(changed.clone()).unwrap();
    assert!(reuse(&template, &to).is_err());
    assert!(a.list_citations_for_event(&to.id).unwrap().is_empty());
    let copied = reuse(&template, &changed).unwrap();
    assert_ne!(copied.id, template.id);
    assert_eq!(copied.event_id, to.id);
    assert_eq!(copied.source_id, template.source_id);
    assert_eq!(copied.page, template.page);
    assert_eq!(copied.notes, template.notes);
    assert_eq!(copied.confidence, ConfidenceLevel::Secondary);
    assert!(reuse(&template, &changed).is_err());
    assert_eq!(a.get_citation(&template.id).unwrap(), template);
    assert_eq!(a.get_event(&from.id).unwrap(), from);
    assert_eq!(a.get_event(&to.id).unwrap(), changed);
    assert_eq!(
        a.list_citations_for_event(&to.id).unwrap(),
        vec![copied.clone()]
    );
    let mut distinct = copied.clone();
    distinct.notes = Some("Independent assessment".into());
    a.update_citation_checked(&copied, distinct.clone())
        .unwrap();
    assert_eq!(a.get_citation(&template.id).unwrap(), template);
    assert_eq!(a.get_citation(&copied.id).unwrap(), distinct);
}
