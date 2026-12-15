pub mod gedcom;
pub mod json;

pub use gedcom::{export_gedcom, import_gedcom};
pub use json::{export_json, import_json};

/// Publish a consistent GEDCOM exchange file, without overwriting data.
pub fn export_gedcom_file(
    db: &kinforge_storage::Database,
    path: &std::path::Path,
) -> kinforge_core::KinforgeResult<()> {
    export_gedcom_file_report(db, path).map(|_| ())
}

/// Native records omitted or simplified by GEDCOM exchange. Counts are read
/// from the same transaction as the published file, without reading original bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GedcomCoverage {
    pub media: usize,
    pub media_links: usize,
    pub managed_originals: usize,
    pub research_tasks: usize,
    pub evidence_claims: usize,
    pub research_cases: usize,
    pub jurisdictions: usize,
    pub locality_assertions: usize,
    pub person_groups: usize,
    pub person_group_members: usize,
    pub unused_places: usize,
    pub places_with_coordinates_or_hierarchy: usize,
    pub repository_media_extensions: usize,
}
impl GedcomCoverage {
    fn inspect(db: &kinforge_storage::Database) -> kinforge_core::KinforgeResult<Self> {
        let media = db.list_media()?;
        let mut media_links = 0;
        for m in &media {
            media_links += db.list_media_links_for_media(&m.id)?.len();
        }
        let places = db.list_places()?;
        let used: std::collections::HashSet<_> = db
            .list_all_events()?
            .into_iter()
            .filter_map(|e| e.place_id)
            .collect();
        let groups = db.list_person_groups()?;
        let mut repository_media_extensions = 0;
        for source in db.list_sources()? {
            for holding in source.repository_holdings {
                for call in holding.call_numbers {
                    repository_media_extensions += call
                        .media_types
                        .iter()
                        .enumerate()
                        .filter(|(i, media)| !gedcom::standard_holding_media(*i, media))
                        .count();
                }
            }
        }

        Ok(Self {
            media: media.len(),
            repository_media_extensions,
            media_links,
            managed_originals: db.list_original_info()?.len(),
            research_tasks: db.list_tasks()?.len(),
            evidence_claims: db.list_claims()?.len(),
            research_cases: db.list_research_cases()?.len(),
            jurisdictions: db.list_jurisdictions()?.len(),
            locality_assertions: db.list_locality_assertions()?.len(),
            person_groups: groups.len(),
            person_group_members: groups.iter().map(|g| g.members.len()).sum(),
            unused_places: places.iter().filter(|p| !used.contains(&p.id)).count(),
            places_with_coordinates_or_hierarchy: places
                .iter()
                .filter(|p| p.latitude.is_some() || p.longitude.is_some() || p.parent_id.is_some())
                .count(),
        })
    }
}
impl std::fmt::Display for GedcomCoverage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "GEDCOM is an exchange format, not a native backup. Omitted: {} media records, {} media links, {} managed originals, {} research tasks, {} evidence claims, {} research cases, {} historical jurisdictions, {} locality assertions, {} person groups ({} memberships), {} unused places. Location metadata simplified: {} places. Additional or nonstandard repository media classifications in private extensions: {} (may be lost in third-party software). Internal identities and Kinforge-specific extensions may not survive external software. Retain a native backup or JSON archive.", self.media,self.media_links,self.managed_originals,self.research_tasks,self.evidence_claims,self.research_cases,self.jurisdictions,self.locality_assertions,self.person_groups,self.person_group_members,self.unused_places,self.places_with_coordinates_or_hierarchy,self.repository_media_extensions)
    }
}

pub fn export_gedcom_file_report(
    db: &kinforge_storage::Database,
    path: &std::path::Path,
) -> kinforge_core::KinforgeResult<GedcomCoverage> {
    let mut coverage = None;
    kinforge_storage::backup::publish_new_file(path, |file| {
        db.atomic(|| {
            let report = GedcomCoverage::inspect(db)?;
            export_gedcom(db, &mut std::io::BufWriter::new(file))?;
            coverage = Some(report);
            Ok(())
        })
    })?;
    coverage.ok_or_else(|| {
        kinforge_core::KinforgeError::ImportExport("GEDCOM coverage was not captured".into())
    })
}

/// Publish a consistent JSON export to a new path without overwriting data.
pub fn export_json_file(
    db: &kinforge_storage::Database,
    path: &std::path::Path,
) -> kinforge_core::KinforgeResult<()> {
    kinforge_storage::backup::publish_new_file(path, |file| {
        export_json(db, &mut std::io::BufWriter::new(file))
    })
}

/// Statistics returned after any import operation.
#[derive(Debug, Default)]
pub struct ImportStats {
    pub people: usize,
    pub events: usize,
    pub sources: usize,
    pub relationships: usize,
    pub places: usize,
    pub duplicates_skipped: usize,
}

#[cfg(test)]
mod exchange_coverage_tests {
    use super::*;
    use kinforge_core::models::*;
    use kinforge_storage::Database;

    #[test]
    fn exchange_reports_native_omissions_and_failed_export_never_publishes() {
        let db = Database::open_in_memory().unwrap();
        let a = Person::new(Sex::Unknown);
        let b = Person::new(Sex::Unknown);
        db.insert_person(&a).unwrap();
        db.insert_person(&b).unwrap();
        let mut place = Place::new("Test place");
        place.latitude = Some(48.0);
        place.longitude = Some(7.0);
        db.insert_place(&place).unwrap();
        db.insert_place(&Place::new("Unused place")).unwrap();
        let mut birth = Event::new(EventType::Birth, a.id.clone());
        birth.place_id = Some(place.id.clone());
        db.insert_event(&birth).unwrap();
        let mut source = Source::new("Synthetic register");
        let mut repository = RepositoryRecord::new("Synthetic archive");
        repository.provenance = "Synthetic directory".into();
        db.insert_archival_repository(&repository).unwrap();
        let mut holding = RepositoryHolding::new(repository.id);
        holding.call_numbers = vec![
            RepositoryCallNumber {
                number: "A".into(),
                media_types: vec!["book".into(), "microfilm".into()],
            },
            RepositoryCallNumber {
                number: "B".into(),
                media_types: vec!["Digital scan".into(), "photo".into()],
            },
            RepositoryCallNumber {
                number: "C".into(),
                media_types: vec!["film".into()],
            },
        ];
        source.set_repository_holdings(vec![holding]);
        db.insert_source(&source).unwrap();
        let mut claim = EvidenceClaim::new(a.id.clone(), source.id);
        claim.field = "Mother".into();
        claim.proposed_value = "Unresolved".into();
        db.insert_claim(&claim).unwrap();
        db.insert_task(&Task::new("Synthetic task")).unwrap();
        let media = Media::new("Synthetic original", MediaType::Document);
        db.insert_media(&media).unwrap();
        db.insert_media_link(&MediaLink::new(
            media.id.clone(),
            MediaEntityType::Person,
            a.id.as_str(),
        ))
        .unwrap();
        let original = kinforge_storage::originals::ManagedOriginal::new(
            media.id.clone(),
            "test.bin".into(),
            vec![1, 2, 3],
        )
        .unwrap();
        db.insert_original(&original).unwrap();

        let dir = std::env::temp_dir().join(format!("kf-exchange-{}", PersonId::new()));
        std::fs::create_dir(&dir).unwrap();
        struct Cleanup(std::path::PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let _cleanup = Cleanup(dir.clone());
        let output = dir.join("exchange.ged");
        let coverage = export_gedcom_file_report(&db, &output).unwrap();
        assert_eq!(
            coverage,
            GedcomCoverage {
                media: 1,
                media_links: 1,
                managed_originals: 1,
                research_tasks: 1,
                evidence_claims: 1,
                research_cases: 0,
                jurisdictions: 0,
                locality_assertions: 0,
                person_groups: 0,
                person_group_members: 0,
                unused_places: 1,
                places_with_coordinates_or_hierarchy: 1,
                repository_media_extensions: 3
            }
        );
        assert!(coverage.to_string().contains("not a native backup"));
        assert!(coverage.to_string().contains("private extensions: 3"));

        let bytes = std::fs::read(&output).unwrap();
        assert!(export_gedcom_file_report(&db, &output).is_err());
        assert_eq!(std::fs::read(&output).unwrap(), bytes);

        let mut joint = Event::new(EventType::Marriage, a.id.clone());
        joint.partner_id = Some(b.id.clone());
        db.insert_event(&joint).unwrap();
        let failed = dir.join("failed.ged");
        assert!(export_gedcom_file_report(&db, &failed).is_err());
        assert!(!failed.exists());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        assert_eq!(db.list_original_info().unwrap().len(), 1);
        assert_eq!(db.list_claims().unwrap().len(), 1);
        assert_eq!(db.list_all_events().unwrap().len(), 2);
    }
}
