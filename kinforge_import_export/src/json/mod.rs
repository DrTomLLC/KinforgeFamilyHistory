use kinforge_core::{models::*, KinforgeError, KinforgeResult};
use kinforge_storage::Database;
use serde::{Deserialize, Serialize};
use std::io::{BufReader, Read, Write};

use crate::ImportStats;

mod selection;
pub use selection::{SelectedArchive, SelectionReport};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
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
    #[serde(default)]
    originals: Option<Vec<kinforge_storage::originals::ManagedOriginal>>,
    #[serde(default)]
    claims: Option<Vec<EvidenceClaim>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    research_cases: Option<Vec<ResearchCase>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    jurisdictions: Option<Vec<JurisdictionRecord>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    person_groups: Option<Vec<PersonGroup>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    archival_repositories: Option<Vec<RepositoryRecord>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    locality_assertions: Option<Vec<LocalityAssertion>>,
}

pub fn export_json<W: Write>(db: &Database, writer: &mut W) -> KinforgeResult<()> {
    db.atomic(|| export_json_snapshot(db, writer))
}

fn export_json_snapshot<W: Write>(db: &Database, writer: &mut W) -> KinforgeResult<()> {
    let export = collect_archive(db)?;
    serde_json::to_writer_pretty(&mut *writer, &export)
        .map_err(|e| KinforgeError::ImportExport(e.to_string()))?;
    writer.flush()?;
    Ok(())
}

// Caller must hold a consistent database transaction.
fn collect_archive(db: &Database) -> KinforgeResult<KinforgeExport> {
    let mut archive = collect_archive_metadata(db)?;
    archive.originals = Some(db.list_portable_originals()?);
    Ok(archive)
}

// Shared snapshot metadata; original bytes are loaded only after scope selection.
fn collect_archive_metadata(db: &Database) -> KinforgeResult<KinforgeExport> {
    let media = db.list_media()?;
    let mut media_links = Vec::new();
    for item in &media {
        media_links.extend(db.list_media_links_for_media(&item.id)?);
    }
    let events = db.list_all_events()?;
    let claims = db.list_claims()?;
    let research_cases = db.list_research_cases()?;
    let jurisdictions = db.list_jurisdictions()?;
    let locality_assertions = db.list_locality_assertions()?;
    let person_groups = db.list_person_groups()?;
    let archival_repositories = db.list_archival_repositories()?;
    let sources = db.list_sources()?;
    let version = if !locality_assertions.is_empty() {"1.12.0"} else if sources.iter().any(|source| !source.repository_holdings.is_empty()) {"1.11.0"} else if !archival_repositories.is_empty() {"1.10.0"} else if !person_groups.is_empty() {"1.9.0"} else if !jurisdictions.is_empty() {"1.8.0"} else if !research_cases.is_empty() { "1.7.0" } else if claims.iter().any(|c| c.translation.is_some() || c.translation_notes.is_some()) { "1.6.0" } else if events.iter().any(|e| matches!(&e.event_type, EventType::Other(label) if !matches!(label.parse::<EventType>().unwrap(), EventType::Other(_)))) { "1.5.0" } else if events.iter().any(|e| e.description.is_some() || matches!(e.event_type, EventType::DivorceFiled | EventType::Christening | EventType::AdultChristening)) { "1.4.0" } else if events.iter().any(|e| e.partner_id.is_some() || e.additional_parent_id.is_some() || e.event_type == EventType::Adoption) { "1.3.0" } else { "1.2.0" };
    Ok(KinforgeExport {
        version: version.to_string(),
        people: db.list_people()?,
        events,
        places: db.list_places()?,
        relationships: db.list_all_relationships()?,
        sources,
        citations: db.list_all_citations()?,
        media: Some(media),
        media_links: Some(media_links),
        tasks: Some(db.list_tasks()?),
        originals: Some(Vec::new()),
        claims: Some(claims),
        research_cases: matches!(
            version,
            "1.7.0" | "1.8.0" | "1.9.0" | "1.10.0" | "1.11.0" | "1.12.0"
        )
        .then_some(research_cases),
        jurisdictions: matches!(version, "1.8.0" | "1.9.0" | "1.10.0" | "1.11.0" | "1.12.0")
            .then_some(jurisdictions),
        person_groups: matches!(version, "1.9.0" | "1.10.0" | "1.11.0" | "1.12.0")
            .then_some(person_groups),
        archival_repositories: matches!(version, "1.10.0" | "1.11.0" | "1.12.0")
            .then_some(archival_repositories),
        locality_assertions: (version == "1.12.0").then_some(locality_assertions),
    })
}

/// A complete, validated archive with the existing JSON wire representation.
/// Private contents prevent mutation after validation.
#[derive(Serialize)]
#[serde(transparent)]
pub struct PortableArchive(KinforgeExport);

impl<'de> Deserialize<'de> for PortableArchive {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let archive = KinforgeExport::deserialize(deserializer)?;
        validate_archive(archive)
            .map(Self)
            .map_err(serde::de::Error::custom)
    }
}

impl PortableArchive {
    pub fn snapshot(db: &Database) -> KinforgeResult<Self> {
        db.atomic(|| validate_archive(collect_archive(db)?).map(Self))
    }

    /// Exact individual records in the retained archive, for review only.
    pub fn people(&self) -> &[Person] {
        &self.0.people
    }

    pub fn counts(&self) -> ArchiveCounts {
        counts_of(&self.0)
    }

    pub fn merge_additive(self, db: &Database) -> KinforgeResult<AdditiveMergeStats> {
        merge_archive_additive(db, self.0)
    }

    /// Compare record identities and contents without inserting anything.
    /// Foreign-key and other insertion constraints are still checked at commit.
    /// This preview is advisory: a later transfer must reconcile again.
    pub fn preview_additive(&mut self, db: &Database) -> KinforgeResult<AdditiveMergeStats> {
        db.atomic(|| reconcile_archive(db, &mut self.0, false))
    }
}

pub fn import_json<R: Read>(db: &Database, reader: &mut R) -> KinforgeResult<ImportStats> {
    db.atomic(|| import_json_inner(db, reader))
}

fn import_json_inner<R: Read>(db: &Database, reader: &mut R) -> KinforgeResult<ImportStats> {
    // Deserialize directly from a bounded buffer, without retaining a second
    // complete UTF-8 copy of the archive. Validation precedes all inserts.
    let export: KinforgeExport = serde_json::from_reader(BufReader::new(reader)).map_err(|e| {
        if let Some(kind) = e.io_error_kind() {
            KinforgeError::Io(std::io::Error::new(kind, e))
        } else {
            KinforgeError::ImportExport(e.to_string())
        }
    })?;
    insert_archive(db, validate_archive(export)?)
}

fn parse_archive(content: &str) -> KinforgeResult<KinforgeExport> {
    let export: KinforgeExport =
        serde_json::from_str(content).map_err(|e| KinforgeError::ImportExport(e.to_string()))?;
    validate_archive(export)
}

fn validate_archive(mut export: KinforgeExport) -> KinforgeResult<KinforgeExport> {
    if matches!(export.version.as_str(), "1.10.0" | "1.11.0" | "1.12.0")
        != export.archival_repositories.is_some()
    {
        return Err(KinforgeError::ImportExport(
            "Archival repositories require complete archive v1.10.0".into(),
        ));
    }
    if !matches!(export.version.as_str(), "1.11.0" | "1.12.0")
        && export
            .sources
            .iter()
            .any(|source| !source.repository_holdings.is_empty())
    {
        return Err(KinforgeError::ImportExport(
            "Structured holdings require native archive v1.11.0".into(),
        ));
    }
    if (export.version == "1.12.0") != export.locality_assertions.is_some() {
        return Err(KinforgeError::ImportExport(
            "Locality assertions require complete archive v1.12.0".into(),
        ));
    }
    let place_ids: std::collections::HashSet<_> = export.places.iter().map(|p| &p.id).collect();
    let mut locality_ids = std::collections::HashSet::new();
    for record in export.locality_assertions.as_deref().unwrap_or_default() {
        record.validate()?;
        if !locality_ids.insert(&record.id) || !place_ids.contains(&record.place_id) {
            return Err(KinforgeError::ImportExport(
                "Duplicate locality assertion or unresolved locality reference".into(),
            ));
        }
    }
    let mut repository_ids = std::collections::HashSet::new();
    for record in export.archival_repositories.as_deref().unwrap_or_default() {
        record.validate()?;
        if !repository_ids.insert(&record.id) {
            return Err(KinforgeError::ImportExport(
                "Duplicate archival repository identity".into(),
            ));
        }
    }
    if export.sources.iter().any(|source| {
        source
            .repository_ids()
            .any(|id| !repository_ids.contains(id))
    }) {
        return Err(KinforgeError::ImportExport(
            "Source refers to an archival repository absent from the archive".into(),
        ));
    }

    if let Some(groups) = export.person_groups.as_mut() {
        let mut group_ids = std::collections::HashSet::new();
        for group in groups {
            if !group_ids.insert(group.id.clone())
                || group.name.trim().is_empty()
                || group.name != group.name.trim()
            {
                return Err(KinforgeError::ImportExport(
                    "Invalid or duplicate person group".into(),
                ));
            }
            group.members.sort_by_key(PersonId::as_str);
            if group.members.windows(2).any(|pair| pair[0] == pair[1]) {
                return Err(KinforgeError::ImportExport(
                    "Duplicate person group membership".into(),
                ));
            }
        }
    }
    if matches!(
        export.version.as_str(),
        "1.9.0" | "1.10.0" | "1.11.0" | "1.12.0"
    ) != export.person_groups.is_some()
    {
        return Err(KinforgeError::ImportExport(
            "Person groups require complete archive v1.9.0".into(),
        ));
    }
    if matches!(
        export.version.as_str(),
        "1.8.0" | "1.9.0" | "1.10.0" | "1.11.0" | "1.12.0"
    ) != export.jurisdictions.is_some()
    {
        return Err(KinforgeError::ImportExport(
            "Jurisdictions require complete archive v1.8.0".into(),
        ));
    }
    if matches!(
        export.version.as_str(),
        "1.7.0" | "1.8.0" | "1.9.0" | "1.10.0" | "1.11.0" | "1.12.0"
    ) != export.research_cases.is_some()
    {
        return Err(KinforgeError::ImportExport(
            "Research cases require complete archive v1.7.0".into(),
        ));
    }
    if !matches!(
        export.version.as_str(),
        "1.6.0" | "1.7.0" | "1.8.0" | "1.9.0" | "1.10.0" | "1.11.0" | "1.12.0"
    ) && export.claims.as_ref().is_some_and(|claims| {
        claims
            .iter()
            .any(|c| c.translation.is_some() || c.translation_notes.is_some())
    }) {
        return Err(KinforgeError::ImportExport(
            "Translation fields require archive version 1.6.0".into(),
        ));
    }
    match export.version.as_str() {
        "0.1.0" => {}
        "1.0.0"
            if export.media.is_some() && export.media_links.is_some() && export.tasks.is_some() => {
        }
        "1.0.0" => {
            return Err(KinforgeError::ImportExport(
                "Incomplete v1.0.0 archive".into(),
            ))
        }
        "1.1.0"
            if export.media.is_some()
                && export.media_links.is_some()
                && export.tasks.is_some()
                && export.originals.is_some() => {}
        "1.1.0" => {
            return Err(KinforgeError::ImportExport(
                "Incomplete v1.1.0 archive".into(),
            ))
        }
        "1.2.0" | "1.3.0" | "1.4.0" | "1.5.0" | "1.6.0" | "1.7.0" | "1.8.0" | "1.9.0"
        | "1.10.0" | "1.11.0" | "1.12.0"
            if export.media.is_some()
                && export.media_links.is_some()
                && export.tasks.is_some()
                && export.originals.is_some()
                && export.claims.is_some() => {}
        "1.2.0" | "1.3.0" | "1.4.0" | "1.5.0" | "1.6.0" | "1.7.0" | "1.8.0" | "1.9.0"
        | "1.10.0" | "1.11.0" | "1.12.0" => {
            return Err(KinforgeError::ImportExport(
                "Incomplete modern archive".into(),
            ))
        }
        other => {
            return Err(KinforgeError::ImportExport(format!(
                "Unsupported archive version {other}"
            )))
        }
    }
    if !matches!(
        export.version.as_str(),
        "1.3.0"
            | "1.4.0"
            | "1.5.0"
            | "1.6.0"
            | "1.7.0"
            | "1.8.0"
            | "1.9.0"
            | "1.10.0"
            | "1.11.0"
            | "1.12.0"
    ) && export.events.iter().any(|e| {
        e.partner_id.is_some()
            || e.additional_parent_id.is_some()
            || e.event_type == EventType::Adoption
    }) {
        return Err(KinforgeError::ImportExport(
            "Joint and adoption events require archive v1.3.0".into(),
        ));
    }
    if !matches!(
        export.version.as_str(),
        "1.4.0" | "1.5.0" | "1.6.0" | "1.7.0" | "1.8.0" | "1.9.0" | "1.10.0" | "1.11.0" | "1.12.0"
    ) && export.events.iter().any(|e| {
        e.description.is_some()
            || matches!(
                e.event_type,
                EventType::DivorceFiled | EventType::Christening | EventType::AdultChristening
            )
    }) {
        return Err(KinforgeError::ImportExport(
            "Event descriptions and distinct historical event types require archive v1.4.0".into(),
        ));
    }
    if let Some(originals) = &export.originals {
        let mut size = 0u64;
        for original in originals {
            original.verify()?;
            size += original.bytes.len() as u64;
            if size > kinforge_storage::originals::MAX_PORTABLE_ORIGINAL_BYTES {
                return Err(KinforgeError::ImportExport(
                    "Portable originals exceed 128 MiB limit".into(),
                ));
            }
        }
    }
    Ok(export)
}

fn insert_archive(db: &Database, export: KinforgeExport) -> KinforgeResult<ImportStats> {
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
            return Err(KinforgeError::ImportExport(
                "Unresolved place parent or cycle".into(),
            ));
        }
        pending = remaining;
    }
    for person in &export.people {
        db.insert_person(person)?;
        stats.people += 1;
    }
    for record in export.archival_repositories.as_deref().unwrap_or_default() {
        db.insert_archival_repository(record)?;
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
            MediaEntityType::Person => PersonId::from_str(&link.entity_id)
                .ok()
                .is_some_and(|id| db.get_person(&id).is_ok()),
            MediaEntityType::Event => EventId::from_str(&link.entity_id)
                .ok()
                .is_some_and(|id| db.get_event(&id).is_ok()),
            MediaEntityType::Source => SourceId::from_str(&link.entity_id)
                .ok()
                .is_some_and(|id| db.get_source(&id).is_ok()),
        };
        if !valid {
            return Err(KinforgeError::ImportExport(format!(
                "Unresolved media link {}",
                link.id
            )));
        }
        db.insert_media_link(&link)?;
    }
    for original in export.originals.unwrap_or_default() {
        db.insert_original(&original)?;
    }
    for claim in export.claims.unwrap_or_default() {
        db.insert_claim(&claim)?;
    }
    for record in export.jurisdictions.unwrap_or_default() {
        db.insert_jurisdiction(&record)?;
    }
    for record in export.locality_assertions.unwrap_or_default() {
        db.insert_locality_assertion(&record)?;
    }
    for case in export.research_cases.unwrap_or_default() {
        db.insert_research_case(&case)?;
    }
    for group in export.person_groups.unwrap_or_default() {
        db.insert_person_group(&group)?;
    }
    for task in export.tasks.unwrap_or_default() {
        db.insert_task(&task)?;
    }
    Ok(stats)
}

/// Counts all archive collections, including managed file bytes.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArchiveCounts {
    pub people: usize,
    pub events: usize,
    pub places: usize,
    pub relationships: usize,
    pub sources: usize,
    pub citations: usize,
    pub media: usize,
    pub media_links: usize,
    pub tasks: usize,
    pub originals: usize,
    pub claims: usize,
    #[serde(default)]
    pub research_cases: usize,
    #[serde(default)]
    pub jurisdictions: usize,
    #[serde(default)]
    pub locality_assertions: usize,
    #[serde(default)]
    pub person_groups: usize,
    #[serde(default)]
    pub person_group_members: usize,
    #[serde(default)]
    pub archival_repositories: usize,
}

impl ArchiveCounts {
    pub fn total(&self) -> usize {
        self.people
            + self.events
            + self.places
            + self.relationships
            + self.sources
            + self.citations
            + self.media
            + self.media_links
            + self.tasks
            + self.originals
            + self.claims
            + self.research_cases
            + self.jurisdictions
            + self.locality_assertions
            + self.person_groups
            + self.archival_repositories
    }
}

pub fn archive_counts(content: &str) -> KinforgeResult<ArchiveCounts> {
    Ok(counts_of(&parse_archive(content)?))
}

fn counts_of(a: &KinforgeExport) -> ArchiveCounts {
    ArchiveCounts {
        people: a.people.len(),
        events: a.events.len(),
        places: a.places.len(),
        relationships: a.relationships.len(),
        sources: a.sources.len(),
        citations: a.citations.len(),
        media: a.media.as_ref().map_or(0, Vec::len),
        media_links: a.media_links.as_ref().map_or(0, Vec::len),
        tasks: a.tasks.as_ref().map_or(0, Vec::len),
        originals: a.originals.as_ref().map_or(0, Vec::len),
        claims: a.claims.as_ref().map_or(0, Vec::len),
        research_cases: a.research_cases.as_ref().map_or(0, Vec::len),
        jurisdictions: a.jurisdictions.as_ref().map_or(0, Vec::len),
        locality_assertions: a.locality_assertions.as_ref().map_or(0, Vec::len),
        person_groups: a.person_groups.as_ref().map_or(0, Vec::len),
        archival_repositories: a.archival_repositories.as_ref().map_or(0, Vec::len),
        person_group_members: a
            .person_groups
            .as_ref()
            .map_or(0, |groups| groups.iter().map(|g| g.members.len()).sum()),
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct AdditiveMergeStats {
    pub inserted: usize,
    pub identical: usize,
}

// Reject duplicate remote IDs, including identical repetitions. A shared UUID
// with different contents is a conflict, not a duplicate to silently ignore.
fn filter_new<T: PartialEq>(
    remote: &mut Vec<T>,
    local: &[T],
    kind: &str,
    id: impl Fn(&T) -> String,
    stats: &mut AdditiveMergeStats,
    retain_additions: bool,
) -> KinforgeResult<()> {
    use std::collections::{HashMap, HashSet};
    let existing: HashMap<_, _> = local.iter().map(|r| (id(r), r)).collect();
    let mut seen = HashSet::new();
    for record in remote.iter() {
        let key = id(record);
        if !seen.insert(key.clone()) {
            return Err(KinforgeError::ImportExport(format!(
                "Duplicate {kind} ID in snapshot: {key}"
            )));
        }
        match existing.get(&key) {
            Some(old) if *old == record => stats.identical += 1,
            Some(_) => {
                return Err(KinforgeError::ImportExport(format!(
                    "Conflicting {kind} record {key}: no records imported; review both versions"
                )))
            }
            None => stats.inserted += 1,
        }
    }
    if retain_additions {
        remote.retain(|record| !existing.contains_key(&id(record)));
    }
    Ok(())
}

/// Strict additive transfer of a complete archive. No overwrites, deletions,
/// or silent conflicts. All collections commit together or not at all.
pub fn merge_json_additive(db: &Database, content: &str) -> KinforgeResult<AdditiveMergeStats> {
    merge_archive_additive(db, parse_archive(content)?)
}

fn merge_archive_additive(
    db: &Database,
    mut remote: KinforgeExport,
) -> KinforgeResult<AdditiveMergeStats> {
    db.atomic(|| {
        let stats = reconcile_archive(db, &mut remote, true)?;
        insert_archive(db, remote)?;
        Ok(stats)
    })
}

// Caller holds a consistent database transaction. Never inserts records.
fn reconcile_archive(
    db: &Database,
    remote: &mut KinforgeExport,
    retain_additions: bool,
) -> KinforgeResult<AdditiveMergeStats> {
    let mut local = collect_archive_metadata(db)?;
    // Only compare original bytes whose identities occur in the incoming archive.
    // The destination library need not fit within the portable archive size limit.
    if let Some(records) = &remote.originals {
        let incoming: std::collections::HashSet<_> = records.iter().map(|r| &r.media_id).collect();
        local.originals = Some(
            db.list_original_info()?
                .into_iter()
                .filter(|i| incoming.contains(&i.media_id))
                .map(|i| db.get_original(&i.media_id))
                .collect::<KinforgeResult<Vec<_>>>()?,
        );
    }
    let mut stats = AdditiveMergeStats::default();
    macro_rules! filter {
        ($field:ident) => {
            filter_new(
                &mut remote.$field,
                &local.$field,
                stringify!($field),
                |r| r.id.to_string(),
                &mut stats,
                retain_additions,
            )?
        };
    }
    filter!(people);
    filter!(places);
    filter!(sources);
    filter!(events);
    filter!(relationships);
    filter!(citations);
    macro_rules! optional_filter {
        ($field:ident) => {
            if let Some(records) = &mut remote.$field {
                filter_new(
                    records,
                    local.$field.as_deref().unwrap_or_default(),
                    stringify!($field),
                    |r| r.id.to_string(),
                    &mut stats,
                    retain_additions,
                )?;
            }
        };
    }
    optional_filter!(media);
    optional_filter!(media_links);
    optional_filter!(tasks);
    optional_filter!(claims);
    optional_filter!(research_cases);
    optional_filter!(jurisdictions);
    optional_filter!(locality_assertions);
    optional_filter!(person_groups);
    optional_filter!(archival_repositories);
    if let Some(records) = &mut remote.originals {
        filter_new(
            records,
            local.originals.as_deref().unwrap_or_default(),
            "originals",
            |r| r.media_id.to_string(),
            &mut stats,
            retain_additions,
        )?;
    }
    Ok(stats)
}

#[cfg(test)]
mod transaction_tests {
    // Intentionally yields very short reads, including within UTF-8 sequences.
    // A whole-input read_to_string/read_to_end is forbidden by this fixture.
    struct Chunked<'a> {
        data: &'a [u8],
        fail_at_end: bool,
    }
    impl std::io::Read for Chunked<'_> {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            if self.data.is_empty() && self.fail_at_end {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::BrokenPipe,
                    "synthetic reader failure",
                ));
            }
            let n = self.data.len().min(buf.len()).min(3);
            buf[..n].copy_from_slice(&self.data[..n]);
            self.data = &self.data[n..];
            Ok(n)
        }

        fn read_to_string(&mut self, _: &mut String) -> std::io::Result<usize> {
            panic!("must not buffer whole archive as a string");
        }

        fn read_to_end(&mut self, _: &mut Vec<u8>) -> std::io::Result<usize> {
            panic!("must not buffer whole archive as bytes");
        }
    }

    #[test]
    fn buffered_import_accepts_short_reads_and_rejects_invalid_streams_atomically() {
        let source = Database::open_in_memory().unwrap();
        let mut person = Person::new(Sex::Unknown);
        person.notes = Some("Gr\u{00fc}\u{00df}e \u{6771}\u{4eac}".into());
        source.insert_person(&person).unwrap();
        let mut bytes = Vec::new();
        export_json(&source, &mut bytes).unwrap();

        let dest = Database::open_in_memory().unwrap();
        let existing = Person::new(Sex::Female);
        dest.insert_person(&existing).unwrap();
        let mut truncated = bytes.clone();
        truncated.truncate(truncated.len() - 5);
        let mut trailing = bytes.clone();
        trailing.extend_from_slice(b" false");
        for invalid in [&truncated, &trailing, &vec![0xff]] {
            assert!(import_json(
                &dest,
                &mut Chunked {
                    data: invalid,
                    fail_at_end: false
                }
            )
            .is_err());
            assert_eq!(dest.list_people().unwrap(), vec![existing.clone()]);
        }
        assert!(matches!(
            import_json(&dest, &mut Chunked { data: &bytes, fail_at_end: true }),
            Err(KinforgeError::Io(e)) if e.kind() == std::io::ErrorKind::BrokenPipe
        ));
        assert_eq!(dest.list_people().unwrap(), vec![existing.clone()]);
        let stats = import_json(
            &dest,
            &mut Chunked {
                data: &bytes,
                fail_at_end: false,
            },
        )
        .unwrap();
        assert_eq!(stats.people, 1);
        assert_eq!(dest.get_person(&person.id).unwrap(), person);
        assert_eq!(dest.get_person(&existing.id).unwrap(), existing);
    }

    #[test]
    fn jurisdictions_round_trip_merge_and_reject_loss_or_conflicting_ids() {
        use kinforge_core::calendar::CivilDate;
        let db = Database::open_in_memory().unwrap();
        let p = Place::new("Example place");
        db.insert_place(&p).unwrap();
        let a = JurisdictionRecord {
            id: JurisdictionId::new(),
            place_id: p.id.clone(),
            from: CivilDate::parse_iso("1900-01-01").unwrap(),
            to: CivilDate::parse_iso("1981-06-30").unwrap(),
            category: "Municipal".into(),
            name: "Town".into(),
            provenance: "Test citation".into(),
        };
        let mut b = a.clone();
        b.id = JurisdictionId::new();
        b.name = "Competing reading".into();
        db.insert_jurisdiction(&a).unwrap();
        db.insert_jurisdiction(&b).unwrap();
        assert!(db.delete_place(&p.id).is_err());
        let mut bytes = Vec::new();
        export_json(&db, &mut bytes).unwrap();
        let content = String::from_utf8(bytes).unwrap();
        assert_eq!(archive_counts(&content).unwrap().jurisdictions, 2);
        assert!(content.contains("\"version\": \"1.8.0\""));
        let restored = Database::open_in_memory().unwrap();
        import_json(&restored, &mut content.as_bytes()).unwrap();
        assert_eq!(
            restored.list_jurisdictions().unwrap(),
            db.list_jurisdictions().unwrap()
        );
        assert_eq!(restored.list_places().unwrap(), vec![p]);
        assert_eq!(
            merge_json_additive(&restored, &content).unwrap().inserted,
            0
        );
        let mut json: serde_json::Value = serde_json::from_str(&content).unwrap();
        json["jurisdictions"][0]["name"] = "Changed history".into();
        assert!(merge_json_additive(&restored, &json.to_string()).is_err());
        assert_eq!(
            restored.list_jurisdictions().unwrap(),
            db.list_jurisdictions().unwrap()
        );
        json["version"] = "1.7.0".into();
        assert!(archive_counts(&json.to_string()).is_err());
        json["version"] = "1.8.0".into();
        json.as_object_mut().unwrap().remove("jurisdictions");
        assert!(archive_counts(&json.to_string()).is_err());
        let mut json: serde_json::Value = serde_json::from_str(&content).unwrap();
        json["jurisdictions"][0]["place_id"] = serde_json::to_value(PlaceId::new()).unwrap();
        let target = Database::open_in_memory().unwrap();
        assert!(import_json(&target, &mut json.to_string().as_bytes()).is_err());
        assert!(target.list_places().unwrap().is_empty());
        assert!(target.list_jurisdictions().unwrap().is_empty());
    }
    #[test]
    fn research_case_survives_verified_sqlite_snapshot_and_restore() {
        struct Temp(std::path::PathBuf);
        impl Drop for Temp {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let dir = Temp(
            std::env::temp_dir().join(format!("kf-research-backup-{}", ResearchCaseId::new())),
        );
        std::fs::create_dir(&dir.0).unwrap();
        let live = dir.0.join("live.db");
        let backup = dir.0.join("backup.db");
        let restored = dir.0.join("restored.db");
        let db = Database::open(&live).unwrap();
        let p = Person::new(Sex::Unknown);
        db.insert_person(&p).unwrap();
        let mut first = ProofRevision::new(vec![], vec![]);
        first.change_reason = "Initial search plan".into();
        let mut c = ResearchCase::new(p.id.clone(), "Birthplace".into());
        c.revisions.push(first.clone());
        db.insert_research_case(&c).unwrap();
        first.change_reason = "Negative search result".into();
        first.search_coverage = "Reviewed specified register without matching entry".into();
        let c = db.append_research_revision(&c, first).unwrap();
        kinforge_storage::backup::snapshot_file(&live, &backup).unwrap();
        kinforge_storage::backup::verify_snapshot(&backup).unwrap();
        kinforge_storage::backup::restore_to_new_file(&backup, &restored).unwrap();
        let recovered = Database::open(&restored).unwrap();
        assert_eq!(recovered.list_research_cases().unwrap(), vec![c]);
        assert_eq!(recovered.list_people().unwrap(), vec![p]);
    }
    #[test]
    fn research_case_archive_preserves_revisions_and_rejects_stale_or_conflicting_changes() {
        let db = Database::open_in_memory().unwrap();
        let p = Person::new(Sex::Unknown);
        let s = Source::new("Register");
        db.insert_person(&p).unwrap();
        db.insert_source(&s).unwrap();
        let mut a = EvidenceClaim::new(p.id.clone(), s.id.clone());
        a.field = "Mother".into();
        a.proposed_value = "Reading A".into();
        a.transcription = Some("Original spelling".into());
        a.translation = Some("Translation".into());
        db.insert_claim(&a).unwrap();
        let mut first = ProofRevision::new(vec![a.clone()], vec![s.clone()]);
        first.change_reason = "Initial review".into();
        first.hypotheses.push(Hypothesis {
            statement: "Reading A is correct".into(),
            status: HypothesisStatus::Open,
            rationale: "Needs more evidence".into(),
            supporting: vec![a.id.clone()],
            opposing: vec![],
        });
        let mut case = ResearchCase::new(p.id.clone(), "Mother".into());
        case.revisions.push(first.clone());
        db.insert_research_case(&case).unwrap();
        let mut second = first.clone();
        second.change_reason = "Additional review".into();
        second.correlation = "Correlated against independent evidence".into();
        let updated = db.append_research_revision(&case, second.clone()).unwrap();
        assert_eq!(updated.revisions, vec![first, second.clone()]);
        assert!(db.append_research_revision(&case, second).is_err());
        assert!(db.delete_person(&p.id).is_err());
        assert_eq!(db.list_research_cases().unwrap(), vec![updated.clone()]);
        let mut bytes = Vec::new();
        export_json(&db, &mut bytes).unwrap();
        let content = String::from_utf8(bytes).unwrap();
        assert!(content.contains("\"version\": \"1.7.0\""));
        assert_eq!(archive_counts(&content).unwrap().research_cases, 1);
        let restored = Database::open_in_memory().unwrap();
        import_json(&restored, &mut content.as_bytes()).unwrap();
        assert_eq!(
            restored.list_research_cases().unwrap(),
            vec![updated.clone()]
        );
        assert_eq!(restored.list_claims().unwrap(), vec![a]);
        assert_eq!(
            merge_json_additive(&restored, &content).unwrap().inserted,
            0
        );
        let mut conflicting = updated.clone();
        conflicting.revisions[0].change_reason = "Altered historical revision".into();
        let mut archive: serde_json::Value = serde_json::from_str(&content).unwrap();
        archive["research_cases"] = serde_json::to_value(vec![conflicting]).unwrap();
        assert!(merge_json_additive(&restored, &archive.to_string()).is_err());
        assert_eq!(
            restored.list_research_cases().unwrap(),
            vec![updated.clone()]
        );
        archive["version"] = "1.6.0".into();
        assert!(archive_counts(&archive.to_string()).is_err());
        archive["version"] = "1.7.0".into();
        archive.as_object_mut().unwrap().remove("research_cases");
        assert!(archive_counts(&archive.to_string()).is_err());
    }
    #[test]
    fn invalid_research_case_import_rolls_back_all_records() {
        let db = Database::open_in_memory().unwrap();
        let p = Person::new(Sex::Unknown);
        db.insert_person(&p).unwrap();
        let mut revision = ProofRevision::new(vec![], vec![]);
        revision.change_reason = "Review".into();
        let mut c = ResearchCase::new(p.id.clone(), "Question".into());
        c.revisions.push(revision);
        db.insert_research_case(&c).unwrap();
        let mut bytes = Vec::new();
        export_json(&db, &mut bytes).unwrap();
        let mut archive: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        archive["research_cases"][0]["person_id"] = serde_json::to_value(PersonId::new()).unwrap();
        let target = Database::open_in_memory().unwrap();
        assert!(import_json(&target, &mut archive.to_string().as_bytes()).is_err());
        assert!(target.list_people().unwrap().is_empty());
        assert!(target.list_research_cases().unwrap().is_empty());
    }
    use super::*;

    #[test]
    fn structured_repositories_roundtrip_selective_transfer_and_conflict_refusal() {
        let db = Database::open_in_memory().unwrap();
        let mut repository = RepositoryRecord::new("Same-name archive");
        repository.street_address = "12 Main St".into();
        repository.postal_code = "00123".into();
        repository.provenance = "Directory, page 2".into();
        let mut unrelated = repository.clone();
        unrelated.id = RepositoryId::new();
        unrelated.street_address = "14 Main St".into();
        for record in [&repository, &unrelated] {
            db.insert_archival_repository(record).unwrap();
        }
        let mut source = Source::new("Register");
        source.repository = Some("Verbatim repository and call number".into());
        source.repository_id = Some(repository.id.clone());
        db.insert_source(&source).unwrap();
        let person = Person::new(Sex::Unknown);
        db.insert_person(&person).unwrap();
        let event = Event::new(EventType::Birth, person.id.clone());
        db.insert_event(&event).unwrap();
        db.insert_citation(&Citation::new(source.id.clone(), event.id.clone()))
            .unwrap();
        let mut bytes = Vec::new();
        export_json(&db, &mut bytes).unwrap();
        let content = String::from_utf8(bytes.clone()).unwrap();
        assert!(content.contains("1.10.0"));
        assert_eq!(archive_counts(&content).unwrap().archival_repositories, 2);
        let restored = Database::open_in_memory().unwrap();
        import_json(&restored, &mut bytes.as_slice()).unwrap();
        assert_eq!(
            restored.get_archival_repository(&repository.id).unwrap(),
            repository
        );
        assert_eq!(
            restored.get_archival_repository(&unrelated.id).unwrap(),
            unrelated
        );
        assert_eq!(restored.get_source(&source.id).unwrap(), source);
        let selected = SelectedArchive::snapshot(&db, std::slice::from_ref(&person.id)).unwrap();
        assert_eq!(selected.report().included.archival_repositories, 1);
        assert_eq!(selected.report().excluded.archival_repositories, 1);
        let destination = Database::open_in_memory().unwrap();
        selected
            .into_archive()
            .merge_additive(&destination)
            .unwrap();
        assert_eq!(
            destination.list_archival_repositories().unwrap(),
            vec![repository.clone()]
        );
        assert_eq!(destination.get_source(&source.id).unwrap(), source);
        let again = SelectedArchive::snapshot(&db, std::slice::from_ref(&person.id)).unwrap();
        assert_eq!(
            again
                .into_archive()
                .merge_additive(&destination)
                .unwrap()
                .inserted,
            0
        );
        let mut changed = repository.clone();
        changed.street_address = "Conflicting address".into();
        destination.update_archival_repository(&changed).unwrap();
        let conflict = SelectedArchive::snapshot(&db, std::slice::from_ref(&person.id)).unwrap();
        assert!(conflict
            .into_archive()
            .merge_additive(&destination)
            .is_err());
        assert_eq!(
            destination.get_archival_repository(&repository.id).unwrap(),
            changed
        );
        let mut invalid: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        invalid["archival_repositories"] = serde_json::json!([]);
        let invalid_bytes = serde_json::to_vec(&invalid).unwrap();
        let empty = Database::open_in_memory().unwrap();
        assert!(import_json(&empty, &mut invalid_bytes.as_slice()).is_err());
        assert!(empty.list_sources().unwrap().is_empty());
        assert!(empty.list_people().unwrap().is_empty());
        let mut gedcom = Vec::new();
        crate::export_gedcom(&db, &mut gedcom).unwrap();
        let exchanged = Database::open_in_memory().unwrap();
        crate::import_gedcom(std::str::from_utf8(&gedcom).unwrap(), &exchanged).unwrap();
        assert_eq!(exchanged.list_archival_repositories().unwrap().len(), 2);
        let exchanged_source = &exchanged.list_sources().unwrap()[0];
        let mut exchanged_repo = exchanged
            .get_archival_repository(exchanged_source.repository_id.as_ref().unwrap())
            .unwrap();
        exchanged_repo.id = repository.id.clone();
        assert_eq!(exchanged_repo, repository);
        assert_eq!(exchanged_source.repository, source.repository);
    }

    #[test]
    fn duplicate_id_does_not_leave_partial_json_import() {
        let db = Database::open_in_memory().unwrap();
        let person = Person::new(Sex::Unknown);
        let export = KinforgeExport {
            version: "0.1.0".into(),
            people: vec![person.clone(), person],
            events: vec![],
            places: vec![],
            relationships: vec![],
            sources: vec![],
            citations: vec![],
            media: None,
            media_links: None,
            tasks: None,
            originals: None,
            claims: None,
            research_cases: None,
            jurisdictions: None,
            person_groups: None,
            archival_repositories: None,
            locality_assertions: None,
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
        let link = MediaLink::new(
            media.id.clone(),
            MediaEntityType::Person,
            person.id.as_str(),
        );
        db.insert_media_link(&link).unwrap();
        let mut data = Vec::new();
        export_json(&db, &mut data).unwrap();
        let restored = Database::open_in_memory().unwrap();
        import_json(&restored, &mut data.as_slice()).unwrap();
        assert_eq!(restored.list_tasks().unwrap(), vec![task]);
        assert_eq!(restored.list_media().unwrap(), vec![media.clone()]);
        assert_eq!(
            restored.list_media_links_for_media(&media.id).unwrap(),
            vec![link]
        );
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
            version: "0.1.0".into(),
            people: vec![],
            events: vec![],
            places: vec![child.clone(), parent],
            relationships: vec![],
            sources: vec![],
            citations: vec![],
            media: None,
            media_links: None,
            tasks: None,
            originals: None,
            claims: None,
            research_cases: None,
            jurisdictions: None,
            person_groups: None,
            archival_repositories: None,
            locality_assertions: None,
        };
        let data = serde_json::to_vec(&export).unwrap();
        import_json(&db, &mut data.as_slice()).unwrap();
        assert_eq!(db.get_place(&child.id).unwrap().parent_id, child.parent_id);
    }

    #[test]
    fn managed_original_round_trip_and_tampering_rolls_back() {
        use kinforge_storage::originals::ManagedOriginal;
        let db = Database::open_in_memory().unwrap();
        let media = Media::new("Original register", MediaType::Document);
        db.insert_media(&media).unwrap();
        let original = ManagedOriginal::new(
            media.id.clone(),
            "register.pdf".into(),
            vec![0, 255, 10, 13, 128],
        )
        .unwrap();
        db.insert_original(&original).unwrap();
        let mut data = Vec::new();
        export_json(&db, &mut data).unwrap();
        let restored = Database::open_in_memory().unwrap();
        import_json(&restored, &mut data.as_slice()).unwrap();
        assert_eq!(restored.get_original(&media.id).unwrap(), original);
        let mut archive: serde_json::Value = serde_json::from_slice(&data).unwrap();
        archive["originals"][0]["bytes"] = serde_json::Value::String("AAAA".into());
        let corrupt = serde_json::to_vec(&archive).unwrap();
        let other = Database::open_in_memory().unwrap();
        assert!(import_json(&other, &mut corrupt.as_slice()).is_err());
        assert!(other.list_media().unwrap().is_empty());
    }

    #[test]
    fn translation_archive_versions_preserve_originals_and_reject_mislabeled_data() {
        let db = Database::open_in_memory().unwrap();
        let p = Person::new(Sex::Unknown);
        let source = Source::new("Record");
        db.insert_person(&p).unwrap();
        db.insert_source(&source).unwrap();
        let mut claim = EvidenceClaim::new(p.id.clone(), source.id.clone());
        claim.field = "Birth".into();
        claim.proposed_value = "Recorded date".into();
        claim.transcription = Some("Original wording".into());
        db.insert_claim(&claim).unwrap();
        let mut legacy = Vec::new();
        export_json(&db, &mut legacy).unwrap();
        let old: serde_json::Value = serde_json::from_slice(&legacy).unwrap();
        assert_eq!(old["version"], "1.2.0");
        assert!(old["claims"][0].get("translation").is_none());
        claim.translation = Some("Translated wording".into());
        claim.translation_notes = Some("English; uncertain letter".into());
        db.update_claim(&claim).unwrap();
        let mut modern = Vec::new();
        export_json(&db, &mut modern).unwrap();
        let mut archive: serde_json::Value = serde_json::from_slice(&modern).unwrap();
        assert_eq!(archive["version"], "1.6.0");
        let restored = Database::open_in_memory().unwrap();
        import_json(&restored, &mut modern.as_slice()).unwrap();
        assert_eq!(restored.get_claim(&claim.id).unwrap(), claim);
        archive["version"] = serde_json::Value::String("1.5.0".into());
        let invalid = serde_json::to_vec(&archive).unwrap();
        let empty = Database::open_in_memory().unwrap();
        assert!(import_json(&empty, &mut invalid.as_slice()).is_err());
        assert!(empty.list_people().unwrap().is_empty());
        assert!(empty.list_claims().unwrap().is_empty());
    }

    #[test]
    fn competing_claims_roundtrip_without_promoting_to_tree() {
        let db = Database::open_in_memory().unwrap();
        let p = Person::new(Sex::Unknown);
        db.insert_person(&p).unwrap();
        let a = Source::new("Family record");
        let b = Source::new("Church register");
        db.insert_source(&a).unwrap();
        db.insert_source(&b).unwrap();
        let mut ca = EvidenceClaim::new(p.id.clone(), a.id.clone());
        ca.field = "Mother".into();
        ca.proposed_value = "First reading".into();
        ca.transcription = Some("Preserve original spelling".into());
        ca.translation = Some("Separate translated wording".into());
        ca.translation_notes = Some("Target language English; uncertain reading".into());
        ca.source_kind = SourceKind::Original;
        let mut cb = EvidenceClaim::new(p.id.clone(), b.id.clone());
        cb.field = "Mother".into();
        cb.proposed_value = "Different reading".into();
        cb.evidence_kind = EvidenceKind::Direct;
        db.insert_claim(&ca).unwrap();
        db.insert_claim(&cb).unwrap();
        let mut data = Vec::new();
        export_json(&db, &mut data).unwrap();
        let restored = Database::open_in_memory().unwrap();
        import_json(&restored, &mut data.as_slice()).unwrap();
        assert_eq!(restored.list_claims().unwrap(), vec![ca, cb]);
        assert!(restored.list_all_relationships().unwrap().is_empty());
        assert!(restored.delete_person(&p.id).is_err());
        assert!(restored.delete_source(&a.id).is_err());
        assert_eq!(restored.list_claims().unwrap().len(), 2);
    }
}

#[cfg(test)]
mod person_group_exchange_tests {
    use super::*;
    #[test]
    fn bookmarks_roundtrip_and_distinct_library_collision_requires_review() {
        let source = Database::open_in_memory().unwrap();
        let a = Person::new(Sex::Unknown);
        let b = Person::new(Sex::Unknown);
        source.insert_person(&a).unwrap();
        source.insert_person(&b).unwrap();
        source.set_person_bookmark(&a.id, true).unwrap();
        let mut bytes = Vec::new();
        export_json(&source, &mut bytes).unwrap();
        let content = String::from_utf8(bytes.clone()).unwrap();
        let restored = Database::open_in_memory().unwrap();
        import_json(&restored, &mut bytes.as_slice()).unwrap();
        let expected = source.list_person_groups().unwrap();
        assert_eq!(restored.list_person_groups().unwrap(), expected);
        assert_eq!(
            merge_json_additive(&restored, &content).unwrap().inserted,
            0
        );
        restored.set_person_bookmark(&b.id, true).unwrap();
        let existing = restored.list_person_groups().unwrap();
        assert!(merge_json_additive(&restored, &content).is_err());
        assert_eq!(restored.list_person_groups().unwrap(), existing);
        assert_eq!(restored.list_people().unwrap().len(), 2);
    }

    #[test]
    fn group_roundtrip_and_conflicting_additive_import_are_atomic() {
        let source = Database::open_in_memory().unwrap();
        let a = Person::new(Sex::Unknown);
        let b = Person::new(Sex::Unknown);
        source.insert_person(&a).unwrap();
        source.insert_person(&b).unwrap();
        let mut group = PersonGroup::new("Bookmarks");
        group.members.push(b.id.clone());
        source.insert_person_group(&group).unwrap();
        let mut bytes = Vec::new();
        export_json(&source, &mut bytes).unwrap();
        let content = String::from_utf8(bytes.clone()).unwrap();
        assert!(content.contains("1.9.0"));
        assert_eq!(archive_counts(&content).unwrap().person_groups, 1);
        assert_eq!(archive_counts(&content).unwrap().person_group_members, 1);
        let restored = Database::open_in_memory().unwrap();
        import_json(&restored, &mut bytes.as_slice()).unwrap();
        assert_eq!(restored.list_person_groups().unwrap(), vec![group.clone()]);
        assert_eq!(restored.list_people().unwrap().len(), 2);
        assert_eq!(
            merge_json_additive(&restored, &content).unwrap().inserted,
            0
        );
        source.rename_person_group(&group.id, "Conflict").unwrap();
        let mut changed = Vec::new();
        export_json(&source, &mut changed).unwrap();
        assert!(merge_json_additive(&restored, &String::from_utf8(changed).unwrap()).is_err());
        assert_eq!(restored.list_person_groups().unwrap(), vec![group]);
        let mut invalid: serde_json::Value = serde_json::from_str(&content).unwrap();
        invalid["person_groups"][0]["members"][0] = serde_json::json!(PersonId::new());
        let empty = Database::open_in_memory().unwrap();
        assert!(import_json(
            &empty,
            &mut serde_json::to_vec(&invalid).unwrap().as_slice()
        )
        .is_err());
        assert!(empty.list_people().unwrap().is_empty());
        assert!(empty.list_person_groups().unwrap().is_empty());
    }
}
