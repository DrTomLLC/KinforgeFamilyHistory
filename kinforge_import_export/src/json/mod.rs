use kinforge_core::{models::*, KinforgeError, KinforgeResult};
use kinforge_storage::Database;
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};

use crate::ImportStats;

#[derive(Serialize, Deserialize)]
struct KinforgeExport {
    version: String,
    people: Vec<Person>,
    events: Vec<Event>,
    places: Vec<Place>,
    relationships: Vec<Relationship>,
    sources: Vec<Source>,
    citations: Vec<Citation>,
}

pub fn export_json<W: Write>(db: &Database, writer: &mut W) -> KinforgeResult<()> {
    let export = KinforgeExport {
        version: "0.1.0".to_string(),
        people: db.list_people()?,
        events: db.list_all_events()?,
        places: db.list_places()?,
        relationships: db.list_all_relationships()?,
        sources: db.list_sources()?,
        citations: db.list_all_citations()?,
    };

    serde_json::to_writer_pretty(&mut *writer, &export)
        .map_err(|e| KinforgeError::ImportExport(e.to_string()))?;
    writer.flush()?;
    Ok(())
}

pub fn import_json<R: Read>(db: &Database, reader: &mut R) -> KinforgeResult<ImportStats> {
    db.atomic(|| import_json_inner(db, reader))
}

fn import_json_inner<R: Read>(db: &Database, reader: &mut R) -> KinforgeResult<ImportStats> {
    let mut content = String::new();
    reader.read_to_string(&mut content)?;

    let export: KinforgeExport =
        serde_json::from_str(&content).map_err(|e| KinforgeError::ImportExport(e.to_string()))?;

    let mut stats = ImportStats::default();

    // Parents must exist before children; fail atomically on cycles/missing parents.
    let mut pending: Vec<&Place> = export.places.iter().collect();
    while !pending.is_empty() {
        let before = pending.len();
        let mut remaining = Vec::new();
        for place in pending {
            if let Some(parent) = &place.parent_id {
                if db.get_place(parent).is_err() {
                    remaining.push(place);
                    continue;
                }
            }
            db.insert_place(place)?;
            stats.places += 1;
        }
        if remaining.len() == before {
            return Err(KinforgeError::ImportExport("Unresolved place parent or cycle".into()));
        }
        pending = remaining;
    }
    for person in &export.people {
        db.insert_person(person)?;
        stats.people += 1;
    }
    for source in &export.sources {
        db.insert_source(source)?;
        stats.sources += 1;
    }
    for event in &export.events {
        db.insert_event(event)?;
        stats.events += 1;
    }
    for rel in &export.relationships {
        db.insert_relationship(rel)?;
        stats.relationships += 1;
    }
    for citation in &export.citations {
        db.insert_citation(citation)?;
    }

    Ok(stats)
}


#[cfg(test)]
mod transaction_tests {
    use super::*;

    #[test]
    fn duplicate_id_does_not_leave_partial_json_import() {
        let db = Database::open_in_memory().unwrap();
        let person = Person::new(Sex::Unknown);
        let export = KinforgeExport {
            version: "0.1.0".into(), people: vec![person.clone(), person],
            events: vec![], places: vec![], relationships: vec![], sources: vec![], citations: vec![],
        };
        let data = serde_json::to_vec(&export).unwrap();
        assert!(import_json(&db, &mut data.as_slice()).is_err());
        assert!(db.list_people().unwrap().is_empty());
    }

    #[test]
    fn child_before_parent_round_trips() {
        let db = Database::open_in_memory().unwrap();
        let parent = Place::new("Z parent".into());
        let mut child = Place::new("A child".into());
        child.parent_id = Some(parent.id.clone());
        let export = KinforgeExport {
            version: "0.1.0".into(), people: vec![], events: vec![],
            places: vec![child.clone(), parent], relationships: vec![], sources: vec![], citations: vec![],
        };
        let data = serde_json::to_vec(&export).unwrap();
        import_json(&db, &mut data.as_slice()).unwrap();
        assert_eq!(db.get_place(&child.id).unwrap().parent_id, child.parent_id);
    }
}
