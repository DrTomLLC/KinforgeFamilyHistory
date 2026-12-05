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
    // Optional for legacy v0.1.0 only. Required for v1.0.0.
    #[serde(default)]
    media: Option<Vec<Media>>,
    #[serde(default)]
    media_links: Option<Vec<MediaLink>>,
    #[serde(default)]
    tasks: Option<Vec<Task>>,
}

pub fn export_json<W: Write>(db: &Database, writer: &mut W) -> KinforgeResult<()> {
    let media = db.list_media()?;
    let mut media_links = Vec::new();
    for item in &media {
        media_links.extend(db.list_media_links_for_media(&item.id)?);
    }
    let export = KinforgeExport {
        version: "1.0.0".to_string(),
        people: db.list_people()?,
        events: db.list_all_events()?,
        places: db.list_places()?,
        relationships: db.list_all_relationships()?,
        sources: db.list_sources()?,
        citations: db.list_all_citations()?,
        media: Some(media),
        media_links: Some(media_links),
        tasks: Some(db.list_tasks()?),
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

    match export.version.as_str() {
        "0.1.0" => {},
        "1.0.0" if export.media.is_some() && export.media_links.is_some() && export.tasks.is_some() => {},
        "1.0.0" => return Err(KinforgeError::ImportExport("Incomplete v1.0.0 archive".into())),
        other => return Err(KinforgeError::ImportExport(format!("Unsupported archive version {other}"))),
    }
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

    for media in export.media.unwrap_or_default() {
        db.insert_media(&media)?;
    }
    for link in export.media_links.unwrap_or_default() {
        // Validate the polymorphic reference; SQLite cannot enforce it by FK.
        let valid = match link.entity_type {
            MediaEntityType::Person => PersonId::from_str(&link.entity_id).ok().is_some_and(|id| db.get_person(&id).is_ok()),
            MediaEntityType::Event => EventId::from_str(&link.entity_id).ok().is_some_and(|id| db.get_event(&id).is_ok()),
            MediaEntityType::Source => SourceId::from_str(&link.entity_id).ok().is_some_and(|id| db.get_source(&id).is_ok()),
        };
        if !valid {
            return Err(KinforgeError::ImportExport(format!("Unresolved media link {}", link.id)));
        }
        db.insert_media_link(&link)?;
    }
    for task in export.tasks.unwrap_or_default() {
        db.insert_task(&task)?;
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
            media: None, media_links: None, tasks: None,
        };
        let data = serde_json::to_vec(&export).unwrap();
        assert!(import_json(&db, &mut data.as_slice()).is_err());
        assert!(db.list_people().unwrap().is_empty());
    }

    #[test]
    fn archive_preserves_research_tasks_and_media_metadata() {
        let db = Database::open_in_memory().unwrap();
        let person = Person::new(Sex::Unknown);
        db.insert_person(&person).unwrap();
        let mut task = Task::new("Verify original register");
        task.person_id = Some(person.id.clone());
        task.notes = Some("Contradictory evidence".into());
        db.insert_task(&task).unwrap();
        let mut media = Media::new("Register scan", MediaType::Document);
        media.path = Some("documents/register.pdf".into());
        db.insert_media(&media).unwrap();
        let link = MediaLink::new(media.id.clone(), MediaEntityType::Person, person.id.as_str());
        db.insert_media_link(&link).unwrap();
        let mut data = Vec::new();
        export_json(&db, &mut data).unwrap();
        let restored = Database::open_in_memory().unwrap();
        import_json(&restored, &mut data.as_slice()).unwrap();
        assert_eq!(restored.list_tasks().unwrap(), vec![task]);
        assert_eq!(restored.list_media().unwrap(), vec![media.clone()]);
        assert_eq!(restored.list_media_links_for_media(&media.id).unwrap(), vec![link]);
        assert_eq!(restored.get_person(&person.id).unwrap(), person);
    }

    #[test]
    fn rejects_incomplete_or_unknown_archive_without_changes() {
        let db = Database::open_in_memory().unwrap();
        let person = Person::new(Sex::Unknown);
        for version in ["1.0.0", "99.0.0"] {
            let archive = serde_json::json!({
                "version": version, "people": [person], "events": [], "places": [],
                "relationships": [], "sources": [], "citations": []
            });
            let data = serde_json::to_vec(&archive).unwrap();
            assert!(import_json(&db, &mut data.as_slice()).is_err());
            assert!(db.list_people().unwrap().is_empty());
        }
    }

    #[test]
    fn child_before_parent_round_trips() {
        let db = Database::open_in_memory().unwrap();
        let parent = Place::new("Z parent");
        let mut child = Place::new("A child");
        child.parent_id = Some(parent.id.clone());
        let export = KinforgeExport {
            version: "0.1.0".into(), people: vec![], events: vec![],
            places: vec![child.clone(), parent], relationships: vec![], sources: vec![], citations: vec![],
            media: None, media_links: None, tasks: None,
        };
        let data = serde_json::to_vec(&export).unwrap();
        import_json(&db, &mut data.as_slice()).unwrap();
        assert_eq!(db.get_place(&child.id).unwrap().parent_id, child.parent_id);
    }
}
