use kinforge_core::{calendar::CivilDate, models::*};
use kinforge_import_export::json::{
    archive_counts, export_json, import_json, merge_json_additive, SelectedArchive,
};
use kinforge_storage::Database;

#[test]
fn locality_assertions_roundtrip_scope_and_conflicting_ids() {
    let db = Database::open_in_memory().unwrap();
    let place = Place::new("Recorded place");
    let other = Place::new("Other place");
    db.insert_place(&place).unwrap();
    db.insert_place(&other).unwrap();
    let person = Person::new(Sex::Unknown);
    db.insert_person(&person).unwrap();
    let mut event = Event::new(EventType::Birth, person.id.clone());
    event.place_id = Some(place.id.clone());
    db.insert_event(&event).unwrap();
    let name = LocalityAssertion {
        id: LocalityAssertionId::new(),
        place_id: place.id.clone(),
        value: LocalityValue::Name {
            text: "Alte Stadt".into(),
            language: Some("de".into()),
        },
        from: Some(CivilDate::parse_iso("1800-01-01").unwrap()),
        to: None,
        provenance: "Synthetic register".into(),
        notes: Some("Original reading".into()),
    };
    db.insert_locality_assertion(&name).unwrap();
    let mut position = name.clone();
    position.id = LocalityAssertionId::new();
    position.value = LocalityValue::Coordinates {
        latitude: 48.0,
        longitude: 7.0,
        uncertainty_metres: Some(100.0),
    };
    db.insert_locality_assertion(&position).unwrap();
    let mut unrelated = name.clone();
    unrelated.id = LocalityAssertionId::new();
    unrelated.place_id = other.id.clone();
    db.insert_locality_assertion(&unrelated).unwrap();
    let mut bytes = Vec::new();
    export_json(&db, &mut bytes).unwrap();
    let text = String::from_utf8(bytes).unwrap();
    let json: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(json["version"], "1.12.0");
    assert_eq!(archive_counts(&text).unwrap().locality_assertions, 3);
    let target = Database::open_in_memory().unwrap();
    import_json(&target, &mut text.as_bytes()).unwrap();
    assert_eq!(
        target.list_locality_assertions().unwrap(),
        db.list_locality_assertions().unwrap()
    );
    assert_eq!(merge_json_additive(&target, &text).unwrap().inserted, 0);
    let mut conflict = json.clone();
    conflict["locality_assertions"][0]["provenance"] = "Changed provenance".into();
    assert!(merge_json_additive(&target, &conflict.to_string()).is_err());
    assert_eq!(
        target.list_locality_assertions().unwrap(),
        db.list_locality_assertions().unwrap()
    );
    let mut invalid = json.clone();
    invalid["locality_assertions"][0]["place_id"] = serde_json::to_value(PlaceId::new()).unwrap();
    let empty = Database::open_in_memory().unwrap();
    assert!(import_json(&empty, &mut invalid.to_string().as_bytes()).is_err());
    assert!(empty.list_places().unwrap().is_empty());
    let selected = SelectedArchive::snapshot(&db, std::slice::from_ref(&person.id)).unwrap();
    assert_eq!(selected.report().included.locality_assertions, 2);
    assert_eq!(selected.report().excluded.locality_assertions, 1);
    let selected_db = Database::open_in_memory().unwrap();
    selected
        .into_archive()
        .merge_additive(&selected_db)
        .unwrap();
    assert_eq!(
        selected_db.list_locality_assertions().unwrap(),
        db.list_locality_assertions_for_place(&place.id).unwrap()
    );
}
