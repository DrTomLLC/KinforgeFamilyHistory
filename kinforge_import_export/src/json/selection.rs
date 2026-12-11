//! Explicit person selection. Never infer a family member or weaken a joint event.
use super::*;
use std::collections::{HashMap, HashSet};

/// Counts describe the exact selected archive and source-wide exclusions.
/// Shared source text and document contents are not redacted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelectionReport {
    pub included: ArchiveCounts,
    pub excluded: ArchiveCounts,
    pub crossing_relationships: usize,
    pub crossing_events: usize,
    pub shared_media_excluded: usize,
    pub selected_original_bytes: u64,
}

/// An owned, transaction-consistent snapshot for review before transfer.
/// Research cases and groups are deliberately excluded, not partially rewritten.
pub struct SelectedArchive {
    archive: PortableArchive,
    report: SelectionReport,
}

impl SelectedArchive {
    pub fn snapshot(db: &Database, selected: &[PersonId]) -> KinforgeResult<Self> {
        db.atomic(|| select_archive(db, selected))
    }

    pub fn report(&self) -> &SelectionReport {
        &self.report
    }

    pub fn into_archive(self) -> PortableArchive {
        self.archive
    }
}

fn error(message: impl Into<String>) -> KinforgeError {
    KinforgeError::ImportExport(message.into())
}

fn select_archive(db: &Database, selected: &[PersonId]) -> KinforgeResult<SelectedArchive> {
    let selected_ids: HashSet<_> = selected.iter().cloned().collect();
    if selected_ids.is_empty() || selected_ids.len() != selected.len() {
        return Err(error("Select one or more distinct person identifiers"));
    }
    let mut a = collect_archive_metadata(db)?;
    let info = db.list_original_info()?;
    let mut before = counts_of(&a);
    before.originals = info.len();
    a.people.retain(|p| selected_ids.contains(&p.id));
    if a.people.len() != selected_ids.len() {
        return Err(error("A selected person no longer exists"));
    }
    let has = |id: &PersonId| selected_ids.contains(id);
    let mut crossing_relationships = 0;
    a.relationships.retain(|r| {
        let (first, second) = (has(&r.person1_id), has(&r.person2_id));
        crossing_relationships += usize::from(first != second);
        first && second
    });
    let mut crossing_events = 0;
    a.events.retain(|e| {
        let participants = std::iter::once(&e.person_id)
            .chain(e.partner_id.iter())
            .chain(e.additional_parent_id.iter());
        let any = participants.clone().any(has);
        let all = participants.clone().all(has);
        crossing_events += usize::from(any && !all);
        all
    });
    let events: HashSet<_> = a.events.iter().map(|e| e.id.clone()).collect();
    a.citations.retain(|c| events.contains(&c.event_id));
    if let Some(claims) = &mut a.claims {
        claims.retain(|c| has(&c.person_id));
    }
    if let Some(tasks) = &mut a.tasks {
        tasks.retain(|t| t.person_id.as_ref().is_some_and(has));
    }
    let sources: HashSet<_> = a
        .citations
        .iter()
        .map(|c| c.source_id.clone())
        .chain(a.claims.iter().flatten().map(|c| c.source_id.clone()))
        .collect();
    a.sources.retain(|s| sources.contains(&s.id));
    let repository_ids: HashSet<_> = a.sources.iter().flat_map(|s| s.repository_ids()).collect();
    if let Some(records) = &mut a.archival_repositories {
        records.retain(|r| repository_ids.contains(&r.id));
    }

    let parents: HashMap<_, _> = a
        .places
        .iter()
        .map(|p| (p.id.clone(), p.parent_id.clone()))
        .collect();
    let mut places = HashSet::new();
    for place in a.events.iter().filter_map(|e| e.place_id.clone()) {
        let mut cursor = Some(place);
        let mut chain = HashSet::new();
        while let Some(id) = cursor {
            if !chain.insert(id.clone()) {
                return Err(error("Cycle in selected place ancestry"));
            }
            if !places.insert(id.clone()) {
                break;
            }
            cursor = parents
                .get(&id)
                .ok_or_else(|| error("Missing selected place"))?
                .clone();
        }
    }
    a.places.retain(|p| places.contains(&p.id));
    if let Some(records) = &mut a.jurisdictions {
        records.retain(|j| places.contains(&j.place_id));
    }
    if let Some(records) = &mut a.locality_assertions {
        records.retain(|r| places.contains(&r.place_id));
    }
    // A shared attachment is excluded as a whole if any link leaves the scope.
    // This does not imply that the contents of included documents are redacted.
    let mut inside = HashSet::new();
    let mut outside = HashSet::new();
    if let Some(links) = &mut a.media_links {
        for link in links.iter() {
            let keep = match link.entity_type {
                MediaEntityType::Person => PersonId::from_str(&link.entity_id)
                    .ok()
                    .is_some_and(|id| has(&id)),
                MediaEntityType::Event => EventId::from_str(&link.entity_id)
                    .ok()
                    .is_some_and(|id| events.contains(&id)),
                MediaEntityType::Source => SourceId::from_str(&link.entity_id)
                    .ok()
                    .is_some_and(|id| sources.contains(&id)),
            };
            if keep {
                inside.insert(link.media_id.clone());
            } else {
                outside.insert(link.media_id.clone());
            }
        }
        links.retain(|l| inside.contains(&l.media_id) && !outside.contains(&l.media_id));
    }
    let shared_media_excluded = inside.intersection(&outside).count();
    inside.retain(|id| !outside.contains(id));
    if let Some(media) = &mut a.media {
        media.retain(|m| inside.contains(&m.id));
    }
    let selected_info: Vec<_> = info
        .into_iter()
        .filter(|i| inside.contains(&i.media_id))
        .collect();
    let selected_original_bytes = selected_info
        .iter()
        .try_fold(0u64, |total, i| total.checked_add(i.size_bytes))
        .ok_or_else(|| error("Selected original byte count overflow"))?;
    if selected_original_bytes > kinforge_storage::originals::MAX_PORTABLE_ORIGINAL_BYTES {
        return Err(error(
            "Selected originals exceed the portable archive limit",
        ));
    }
    a.originals = Some(
        selected_info
            .iter()
            .map(|i| db.get_original(&i.media_id))
            .collect::<KinforgeResult<Vec<_>>>()?,
    );
    if let Some(cases) = &mut a.research_cases {
        cases.clear();
    }
    if let Some(groups) = &mut a.person_groups {
        groups.clear();
    }
    let a = validate_archive(a)?;
    let included = counts_of(&a);
    macro_rules! excluded {
        ($($field:ident),+) => { ArchiveCounts { $($field: before.$field - included.$field),+ } };
    }
    let excluded = excluded!(
        people,
        events,
        places,
        relationships,
        sources,
        citations,
        media,
        media_links,
        tasks,
        originals,
        claims,
        research_cases,
        jurisdictions,
        locality_assertions,
        person_groups,
        person_group_members,
        archival_repositories
    );
    Ok(SelectedArchive {
        archive: PortableArchive(a),
        report: SelectionReport {
            included,
            excluded,
            crossing_relationships,
            crossing_events,
            shared_media_excluded,
            selected_original_bytes,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use kinforge_storage::originals::ManagedOriginal;

    #[test]
    fn joint_events_claims_and_task_scope_preserve_complete_selected_records() {
        let source = Database::open_in_memory().unwrap();
        let a = Person::new(Sex::Unknown);
        let b = Person::new(Sex::Unknown);
        let other = Person::new(Sex::Unknown);
        for p in [&a, &b, &other] {
            source.insert_person(p).unwrap();
        }
        let mut joint = Event::new(EventType::Marriage, a.id.clone());
        joint.partner_id = Some(b.id.clone());
        source.insert_event(&joint).unwrap();
        let reference = Source::new("Competing records");
        source.insert_source(&reference).unwrap();
        let mut claim = EvidenceClaim::new(a.id.clone(), reference.id.clone());
        claim.field = "Birth date".into();
        claim.proposed_value = "1837".into();
        source.insert_claim(&claim).unwrap();
        let mut excluded_claim = EvidenceClaim::new(other.id.clone(), reference.id.clone());
        excluded_claim.field = "Birth date".into();
        excluded_claim.proposed_value = "1840".into();
        source.insert_claim(&excluded_claim).unwrap();
        let mut task = Task::new("Review selected claim");
        task.person_id = Some(a.id.clone());
        source.insert_task(&task).unwrap();
        source.insert_task(&Task::new("Unassigned task")).unwrap();
        let one = SelectedArchive::snapshot(&source, std::slice::from_ref(&a.id)).unwrap();
        assert_eq!(one.report().crossing_events, 1);
        assert_eq!(one.report().included.events, 0);
        assert_eq!(one.report().included.claims, 1);
        assert_eq!(one.report().excluded.claims, 1);
        assert_eq!(one.report().included.tasks, 1);
        let dest = Database::open_in_memory().unwrap();
        one.into_archive().merge_additive(&dest).unwrap();
        assert_eq!(dest.list_claims().unwrap(), vec![claim.clone()]);
        assert_eq!(dest.list_tasks().unwrap(), vec![task]);
        assert!(dest.list_all_events().unwrap().is_empty());
        let both = SelectedArchive::snapshot(&source, &[a.id, b.id]).unwrap();
        assert_eq!(both.report().crossing_events, 0);
        assert_eq!(both.report().included.events, 1);
        both.into_archive().merge_additive(&dest).unwrap();
        assert_eq!(dest.list_all_events().unwrap(), vec![joint]);
        assert_eq!(dest.list_claims().unwrap(), vec![claim]);
        assert!(dest.get_person(&other.id).is_err());
    }

    #[test]
    fn selected_archive_preserves_dependencies_and_reports_exclusions() {
        let source = Database::open_in_memory().unwrap();
        let a = Person::new(Sex::Unknown);
        let b = Person::new(Sex::Unknown);
        let outside = Person::new(Sex::Unknown);
        for p in [&a, &b, &outside] {
            source.insert_person(p).unwrap();
        }
        let inside = Relationship::new(RelationshipType::Spouse, a.id.clone(), b.id.clone());
        let crossing = Relationship::new(
            RelationshipType::ParentChild,
            outside.id.clone(),
            a.id.clone(),
        );
        source.insert_relationship(&inside).unwrap();
        source.insert_relationship(&crossing).unwrap();
        let country = Place::new("Country");
        let mut town = Place::new("Town");
        town.parent_id = Some(country.id.clone());
        source.insert_place(&country).unwrap();
        source.insert_place(&town).unwrap();
        let unrelated = Place::new("Unrelated");
        source.insert_place(&unrelated).unwrap();
        let mut event = Event::new(EventType::Birth, a.id.clone());
        event.place_id = Some(town.id.clone());
        source.insert_event(&event).unwrap();
        let excluded_event = Event::new(EventType::Birth, outside.id.clone());
        source.insert_event(&excluded_event).unwrap();
        let reference = Source::new("Register");
        let excluded_source = Source::new("Outside record");
        source.insert_source(&reference).unwrap();
        source.insert_source(&excluded_source).unwrap();
        let citation = Citation::new(reference.id.clone(), event.id.clone());
        source.insert_citation(&citation).unwrap();
        source
            .insert_citation(&Citation::new(
                excluded_source.id.clone(),
                excluded_event.id.clone(),
            ))
            .unwrap();
        let media = Media::new("Selected record", MediaType::Photo);
        let shared = Media::new("Shared record", MediaType::Photo);
        for item in [&media, &shared] {
            source.insert_media(item).unwrap();
            source
                .insert_media_link(&MediaLink::new(
                    item.id.clone(),
                    MediaEntityType::Person,
                    a.id.to_string(),
                ))
                .unwrap();
        }
        source
            .insert_media_link(&MediaLink::new(
                shared.id.clone(),
                MediaEntityType::Person,
                outside.id.to_string(),
            ))
            .unwrap();
        let original =
            ManagedOriginal::new(media.id.clone(), "record.png".into(), vec![1, 2, 3]).unwrap();
        source.insert_original(&original).unwrap();
        source
            .insert_original(
                &ManagedOriginal::new(shared.id.clone(), "shared.png".into(), vec![4, 5]).unwrap(),
            )
            .unwrap();
        let mut group = PersonGroup::new("Review collection");
        group.members = vec![a.id.clone(), outside.id.clone()];
        source.insert_person_group(&group).unwrap();
        let selection = SelectedArchive::snapshot(&source, &[a.id.clone(), b.id.clone()]).unwrap();
        let report = selection.report();
        assert_eq!(report.included.people, 2);
        assert_eq!(report.included.relationships, 1);
        assert_eq!(report.crossing_relationships, 1);
        assert_eq!(report.included.events, 1);
        assert_eq!(report.included.places, 2);
        assert_eq!(report.included.sources, 1);
        assert_eq!(report.included.citations, 1);
        assert_eq!(report.included.media, 1);
        assert_eq!(report.included.originals, 1);
        assert_eq!(report.excluded.originals, 1);
        assert_eq!(report.shared_media_excluded, 1);
        assert_eq!(report.selected_original_bytes, 3);
        assert_eq!(report.excluded.person_groups, 1);
        assert_eq!(report.excluded.person_group_members, 2);
        let bytes = serde_json::to_vec(&selection.into_archive()).unwrap();
        let destination = Database::open_in_memory().unwrap();
        let transfer: PortableArchive = serde_json::from_slice(&bytes).unwrap();
        transfer.merge_additive(&destination).unwrap();
        assert_eq!(destination.get_person(&a.id).unwrap(), a);
        assert_eq!(destination.get_person(&b.id).unwrap(), b);
        assert!(destination.get_person(&outside.id).is_err());
        assert_eq!(destination.list_all_relationships().unwrap(), vec![inside]);
        assert_eq!(destination.list_all_events().unwrap(), vec![event]);
        assert_eq!(destination.list_all_citations().unwrap(), vec![citation]);
        assert_eq!(destination.get_original(&media.id).unwrap(), original);
        assert!(destination.get_original(&shared.id).is_err());
        assert!(destination.list_person_groups().unwrap().is_empty());
        assert_eq!(source.list_people().unwrap().len(), 3);
        assert_eq!(source.list_person_groups().unwrap().len(), 1);
        assert_eq!(source.list_person_groups().unwrap()[0].members.len(), 2);
        let repeat: PortableArchive = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(repeat.merge_additive(&destination).unwrap().inserted, 0);
        assert!(SelectedArchive::snapshot(&source, &[]).is_err());
        assert!(SelectedArchive::snapshot(&source, &[a.id.clone(), a.id.clone()]).is_err());
        assert!(SelectedArchive::snapshot(&source, &[PersonId::new()]).is_err());
    }
}
