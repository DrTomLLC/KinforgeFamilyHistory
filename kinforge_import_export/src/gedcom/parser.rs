use kinforge_core::calendar::CivilDate;
use kinforge_core::{models::*, KinforgeError, KinforgeResult};
use kinforge_storage::Database;
use std::collections::HashMap;

use crate::ImportStats;

// ── Public entry point ────────────────────────────────────────────────────────

/// Import a GEDCOM 5.5 file into the database.
pub fn import_gedcom(content: &str, db: &Database) -> KinforgeResult<ImportStats> {
    db.atomic(|| import_gedcom_inner(content, db))
}

// Recognize only fields the importer actually represents. Reject unsupported
// evidence rather than returning a successful but silently incomplete import.
fn validate_record_fields(records: &[GedcomRecord]) -> KinforgeResult<()> {
    let mut xrefs = std::collections::HashSet::new();
    for rec in records {
        if !matches!(rec.tag.as_str(), "INDI" | "FAM" | "SOUR") {
            return Err(KinforgeError::ImportExport(format!(
                "Unsupported GEDCOM record {} @{}@; retain the original file",
                rec.tag, rec.xref_id
            )));
        }
        if !xrefs.insert(&rec.xref_id) {
            return Err(KinforgeError::ImportExport(format!(
                "Duplicate GEDCOM identifier {}",
                rec.xref_id
            )));
        }
        let mut path: Vec<&str> = vec![rec.tag.as_str()];
        let mut singleton_fields = std::collections::HashSet::new();
        for line in &rec.lines {
            let level = usize::from(line.level);
            path.truncate(level);
            let parent = path.last().copied().unwrap_or("");
            let tag = line.tag.as_str();
            let allowed = match path.as_slice() {
                ["INDI"] => {
                    matches!(
                        tag,
                        "NAME" | "SEX" | "NOTE" | "FAMC" | "FAMS" | "ADOP" | "_KF_REL"
                    ) || gedcom_tag_to_event_type(tag).is_some()
                }
                ["FAM"] => matches!(tag, "HUSB" | "WIFE" | "CHIL" | "MARR" | "DIV" | "DIVF"),
                ["SOUR"] => matches!(
                    tag,
                    "TITL" | "AUTH" | "PUBL" | "NOTE" | "DATE" | "_KF_YEAR" | "REPO"
                ),
                ["SOUR", "REPO"] => matches!(tag, "NOTE" | "CONT" | "CONC"),
                ["INDI", "NAME"] => matches!(
                    tag,
                    "GIVN" | "SURN" | "NPFX" | "NSFX" | "TYPE" | "CONT" | "CONC"
                ),
                ["INDI", "FAMC"] => matches!(tag, "PEDI" | "STAT"),
                ["INDI", "_KF_REL"] => matches!(tag, "TYPE" | "NOTE"),
                ["INDI", event]
                    if *event == "ADOP" || gedcom_tag_to_event_type(event).is_some() =>
                {
                    matches!(
                        tag,
                        "DATE" | "PLAC" | "NOTE" | "SOUR" | "TYPE" | "CONT" | "CONC"
                    ) || (*event == "ADOP" && tag == "FAMC")
                }
                ["FAM", "MARR" | "DIV" | "DIVF"] => {
                    matches!(tag, "DATE" | "PLAC" | "NOTE" | "SOUR" | "CONT" | "CONC")
                }
                ["INDI", "ADOP", "FAMC"] => tag == "ADOP",
                ["INDI" | "FAM", _, "SOUR"] => matches!(
                    tag,
                    "PAGE" | "NOTE" | "QUAY" | "_KF_CONFIDENCE" | "DATA" | "CONT" | "CONC"
                ),
                ["INDI" | "FAM", _, "SOUR", "DATA"] => tag == "TEXT",
                _ => {
                    matches!(tag, "CONT" | "CONC")
                        && matches!(
                            parent,
                            "NOTE"
                                | "PLAC"
                                | "GIVN"
                                | "SURN"
                                | "NPFX"
                                | "NSFX"
                                | "TYPE"
                                | "TITL"
                                | "AUTH"
                                | "PUBL"
                                | "REPO"
                                | "PAGE"
                                | "TEXT"
                        )
                }
            };
            if !allowed {
                return Err(KinforgeError::ImportExport(format!(
                    "Unsupported GEDCOM field {}.{} in @{}@; retain the original file",
                    path.join("."),
                    tag,
                    rec.xref_id
                )));
            }
            if matches!(tag, "NOTE" | "REPO") && extract_xref(line.value.as_deref()).is_some() {
                return Err(KinforgeError::ImportExport(format!(
                    "Unsupported shared {} reference in @{}@",
                    tag, rec.xref_id
                )));
            }
            // No destructive last-value-wins behavior for singleton metadata.
            if (level == 1
                && ((rec.tag == "SOUR"
                    && matches!(tag, "TITL" | "AUTH" | "PUBL" | "DATE" | "_KF_YEAR" | "REPO"))
                    || (rec.tag == "INDI" && tag == "SEX")))
                && !singleton_fields.insert(if tag == "_KF_YEAR" { "DATE" } else { tag })
            {
                return Err(KinforgeError::ImportExport(format!(
                    "Repeated GEDCOM field {}.{} in @{}@",
                    rec.tag, tag, rec.xref_id
                )));
            }
            path.push(tag);
        }
    }
    Ok(())
}

// The private extension carries exact relationship records, including duplicate
// evidence records and notes. Standard family edges remain available to other
// readers, and must agree with the extension before it can be trusted.
fn resolve_relationship_extensions(
    records: &[GedcomRecord],
    people: &HashMap<String, PersonId>,
    standard: Vec<Relationship>,
) -> KinforgeResult<Vec<Relationship>> {
    let mut extended = Vec::new();
    for rec in records.iter().filter(|r| r.tag == "INDI") {
        for (i, line) in rec
            .lines
            .iter()
            .enumerate()
            .filter(|(_, l)| l.level == 1 && l.tag == "_KF_REL")
        {
            let target = extract_xref(line.value.as_deref())
                .and_then(|id| people.get(&id))
                .ok_or_else(|| KinforgeError::ImportExport("Unresolved _KF_REL target".into()))?;
            let owner = people
                .get(&rec.xref_id)
                .ok_or_else(|| KinforgeError::ImportExport("Unresolved _KF_REL owner".into()))?;
            let mut kind = None;
            let mut notes = None;
            for (j, sub) in rec
                .lines
                .iter()
                .enumerate()
                .skip(i + 1)
                .take_while(|(_, l)| l.level > 1)
            {
                match (sub.level, sub.tag.as_str()) {
                    (2, "TYPE") => {
                        if kind.is_some() {
                            return Err(KinforgeError::ImportExport(
                                "Repeated _KF_REL TYPE".into(),
                            ));
                        }
                        kind = Some(multiline_value(&rec.lines, j).parse::<RelationshipType>()?);
                    }
                    (2, "NOTE") => {
                        if notes.is_some() {
                            return Err(KinforgeError::ImportExport(
                                "Repeated _KF_REL NOTE".into(),
                            ));
                        }
                        notes = Some(multiline_value(&rec.lines, j));
                    }
                    _ => {}
                }
            }
            let mut rel = Relationship::new(
                kind.ok_or_else(|| KinforgeError::ImportExport("Missing _KF_REL TYPE".into()))?,
                owner.clone(),
                target.clone(),
            );
            rel.notes = notes;
            kinforge_core::validation::validate_relationship(&rel)?;
            extended.push(rel);
        }
    }
    if extended.is_empty() {
        return Ok(standard);
    }
    let project = |rels: &[Relationship]| -> std::collections::HashSet<(String, String, String)> {
        rels.iter()
            .filter(|r| {
                matches!(
                    r.rel_type,
                    RelationshipType::ParentChild
                        | RelationshipType::Spouse
                        | RelationshipType::AdoptiveParent
                        | RelationshipType::Foster
                )
            })
            .map(|r| {
                let mut a = r.person1_id.as_str();
                let mut b = r.person2_id.as_str();
                if r.rel_type == RelationshipType::Spouse && a > b {
                    std::mem::swap(&mut a, &mut b);
                }
                (r.rel_type.to_string(), a, b)
            })
            .collect()
    };
    if project(&standard) != project(&extended) {
        return Err(KinforgeError::ImportExport(
            "Kinforge relationship extensions disagree with standard family records".into(),
        ));
    }
    Ok(extended)
}

// Preserve shared repositories as independent identities, in addition to the
// verbatim source descriptions that existing imports have always retained.
struct ResolvedSharedRecords {
    records: Vec<GedcomRecord>,
    repositories: Vec<RepositoryRecord>,
    source_repositories: HashMap<String, SourceRepositoryResolution>,
}

struct SourceRepositoryResolution {
    primary: RepositoryId,
    holdings: Vec<RepositoryHolding>,
    text: Option<String>,
    exact: bool,
    legacy: bool,
}

fn resolve_shared_records(mut records: Vec<GedcomRecord>) -> KinforgeResult<ResolvedSharedRecords> {
    use std::collections::{HashMap, HashSet};
    let mut ids = HashSet::new();
    let mut notes = HashMap::new();
    let mut repositories = HashMap::new();
    let mut source_repositories: HashMap<String, SourceRepositoryResolution> = HashMap::new();
    for rec in &records {
        if !ids.insert(rec.xref_id.clone()) {
            return Err(KinforgeError::ImportExport(format!(
                "Duplicate GEDCOM identifier {}",
                rec.xref_id
            )));
        }
        if rec.tag == "NOTE" {
            let mut value = rec.root_value.clone().unwrap_or_default();
            for line in &rec.lines {
                match (line.level, line.tag.as_str()) {
                    (1, "CONT") => {
                        value.push('\n');
                        value.push_str(line.value.as_deref().unwrap_or_default());
                    }
                    (1, "CONC") => value.push_str(line.value.as_deref().unwrap_or_default()),
                    _ => {
                        return Err(KinforgeError::ImportExport(format!(
                            "Unsupported shared NOTE field {}",
                            line.tag
                        )))
                    }
                }
            }
            notes.insert(rec.xref_id.clone(), value);
        } else if rec.tag == "REPO" {
            if rec.root_value.is_some() {
                return Err(KinforgeError::ImportExport(
                    "Unsupported REPO root value".into(),
                ));
            }
            let mut fields = Vec::new();
            let mut name = None;
            let mut record = RepositoryRecord::new("");
            let mut provenance = None;
            let mut seen_fields = HashSet::new();
            let mut parent = "";
            let mut address_child = "";
            for (i, line) in rec.lines.iter().enumerate() {
                let tag = line.tag.as_str();
                if line.level == 1 {
                    parent = tag;
                    address_child = "";
                } else if line.level == 2 {
                    address_child = tag;
                }
                let allowed = match (line.level, tag) {
                    (
                        1,
                        "NAME" | "ADDR" | "PHON" | "EMAIL" | "FAX" | "WWW" | "NOTE"
                        | "_KF_PROVENANCE",
                    ) => true,
                    (2, "ADR1" | "ADR2" | "ADR3" | "CITY" | "STAE" | "POST" | "CTRY")
                        if parent == "ADDR" =>
                    {
                        true
                    }
                    (2, "CONT" | "CONC")
                        if matches!(
                            parent,
                            "NAME"
                                | "ADDR"
                                | "NOTE"
                                | "PHON"
                                | "EMAIL"
                                | "FAX"
                                | "WWW"
                                | "_KF_PROVENANCE"
                        ) =>
                    {
                        true
                    }
                    (3, "CONT" | "CONC")
                        if parent == "ADDR"
                            && matches!(
                                address_child,
                                "ADR1" | "ADR2" | "ADR3" | "CITY" | "STAE" | "POST" | "CTRY"
                            ) =>
                    {
                        true
                    }
                    _ => false,
                };
                if !allowed {
                    return Err(KinforgeError::ImportExport(format!(
                        "Unsupported repository field {}",
                        tag
                    )));
                }
                if matches!(tag, "CONT" | "CONC") {
                    continue;
                }
                if tag == "NOTE" && extract_xref(line.value.as_deref()).is_some() {
                    return Err(KinforgeError::ImportExport(
                        "Nested shared repository NOTE not supported".into(),
                    ));
                }
                let value = multiline_value(&rec.lines, i);
                if !matches!(tag, "NOTE" | "FAX") && !seen_fields.insert(tag) {
                    return Err(KinforgeError::ImportExport(format!(
                        "Repeated repository field {tag}; retain the original file"
                    )));
                }
                match tag {
                    "ADDR" => record.street_address = value.clone(),
                    "CITY" => record.locality = value.clone(),
                    "STAE" => record.region = value.clone(),
                    "POST" => record.postal_code = value.clone(),
                    "CTRY" => record.country = value.clone(),
                    "PHON" => record.telephone = value.clone(),
                    "EMAIL" => record.email = value.clone(),
                    "WWW" => record.website = value.clone(),
                    "_KF_PROVENANCE" => {
                        provenance = Some(value);
                        continue;
                    }
                    _ => {}
                }
                if tag == "NAME" {
                    if name.replace(value).is_some() {
                        return Err(KinforgeError::ImportExport(
                            "Repeated repository NAME".into(),
                        ));
                    }
                } else {
                    fields.push(format!("{tag}: {value}"));
                }
            }
            let mut value = name
                .filter(|n| !n.trim().is_empty())
                .ok_or_else(|| KinforgeError::ImportExport("Repository NAME is required".into()))?;
            record.name = value.clone();
            // Address component lines remain in the original transcript. If no
            // free-form ADDR was supplied, use the recorded street components.
            if record.street_address.is_empty() {
                record.street_address = fields
                    .iter()
                    .filter_map(|field| {
                        ["ADR1: ", "ADR2: ", "ADR3: "]
                            .iter()
                            .find_map(|prefix| field.strip_prefix(prefix))
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
            }
            for field in &fields {
                value.push('\n');
                value.push_str(field);
            }
            record.provenance = if let Some(provenance) = provenance {
                // Do not silently discard extra fields alongside the private
                // exact-provenance representation.
                if fields.iter().any(|f| {
                    ["FAX: ", "NOTE: ", "ADR1: ", "ADR2: ", "ADR3: "]
                        .iter()
                        .any(|prefix| f.starts_with(prefix))
                }) {
                    return Err(KinforgeError::ImportExport(
                        "Repository provenance extension conflicts with extra recorded fields"
                            .into(),
                    ));
                }
                provenance
            } else {
                format!(
                    "Imported GEDCOM REPO @{}@ (recorded fields, not independently verified):\n{}",
                    rec.xref_id, value
                )
            };
            record.validate()?;
            repositories.insert(rec.xref_id.clone(), (value, record));
        } else if rec.root_value.as_deref().is_some_and(|s| !s.is_empty()) {
            return Err(KinforgeError::ImportExport(format!(
                "Unsupported root value for {}",
                rec.tag
            )));
        }
    }
    let mut used = HashSet::new();
    for rec in records
        .iter_mut()
        .filter(|r| !matches!(r.tag.as_str(), "NOTE" | "REPO"))
    {
        let repo_lines: Vec<_> = rec
            .lines
            .iter()
            .filter(|l| l.level == 1 && l.tag == "REPO")
            .collect();
        if rec.tag == "SOUR"
            && repo_lines.len() > 1
            && repo_lines
                .iter()
                .any(|line| extract_xref(line.value.as_deref()).is_none())
        {
            return Err(KinforgeError::ImportExport(
                "Multiple inline or mixed repository descriptions are unsupported".into(),
            ));
        }
        let mut resolved = Vec::new();
        let mut i = 0;
        while i < rec.lines.len() {
            let line = &rec.lines[i];
            if let Some(id) = extract_xref(line.value.as_deref())
                .filter(|_| matches!(line.tag.as_str(), "NOTE" | "REPO"))
            {
                let end = rec
                    .lines
                    .iter()
                    .enumerate()
                    .skip(i + 1)
                    .find(|(_, l)| l.level <= line.level)
                    .map(|(j, _)| j)
                    .unwrap_or(rec.lines.len());
                let value = if line.tag == "NOTE" {
                    if end != i + 1 {
                        return Err(KinforgeError::ImportExport(
                            "Unsupported subfields on shared NOTE pointer".into(),
                        ));
                    }
                    notes.get(&id).cloned().ok_or_else(|| {
                        KinforgeError::ImportExport(format!("Unresolved shared NOTE {id}"))
                    })?
                } else {
                    if rec.tag != "SOUR" || line.level != 1 {
                        return Err(KinforgeError::ImportExport(
                            "Repository pointer outside a source".into(),
                        ));
                    }
                    let (description, record) = repositories.get(&id).ok_or_else(|| {
                        KinforgeError::ImportExport(format!("Unresolved REPO {id}"))
                    })?;
                    let mut value = description.clone();
                    let mut holding = RepositoryHolding::new(record.id.clone());
                    let mut legacy = false;
                    let mut exact = false;
                    let mut source_text = None;
                    let mut parent = "";
                    let mut child = "";
                    for (j, sub) in rec.lines.iter().enumerate().take(end).skip(i + 1) {
                        let offset = sub.level - line.level;
                        if offset == 1 {
                            parent = sub.tag.as_str();
                            child = "";
                        } else if offset == 2 {
                            child = sub.tag.as_str();
                        }
                        match (offset, sub.tag.as_str()) {
                            (1, "CALN") => {
                                let number = multiline_value(&rec.lines, j);
                                value.push_str("\nCALN: ");
                                value.push_str(&number);
                                holding.call_numbers.push(RepositoryCallNumber {
                                    number,
                                    media_types: Vec::new(),
                                });
                            }
                            (2, "MEDI" | "_KF_MEDIA") if parent == "CALN" => {
                                let medium = multiline_value(&rec.lines, j);
                                value.push_str("\nMEDI: ");
                                value.push_str(&medium);
                                holding
                                    .call_numbers
                                    .last_mut()
                                    .expect("CALN parent")
                                    .media_types
                                    .push(medium);
                            }
                            (1, "_KF_VERBATIM") if !legacy && sub.value.as_deref() == Some("Y") => {
                                legacy = true;
                            }
                            (1, "_KF_HOLDING") if !exact && sub.value.as_deref() == Some("Y") => {
                                exact = true;
                            }
                            (1, "_KF_SOURCE_TEXT") if source_text.is_none() => {
                                source_text = Some(multiline_value(&rec.lines, j));
                            }
                            (1, "NOTE") if extract_xref(sub.value.as_deref()).is_none() => {
                                let note = multiline_value(&rec.lines, j);
                                append_text(&mut holding.notes, &note, true);
                            }
                            (2, "CONT" | "CONC")
                                if matches!(parent, "CALN" | "NOTE" | "_KF_SOURCE_TEXT") => {}
                            (3, "CONT" | "CONC")
                                if parent == "CALN" && matches!(child, "MEDI" | "_KF_MEDIA") => {}
                            _ => {
                                return Err(KinforgeError::ImportExport(format!(
                                    "Unsupported source repository field {}",
                                    sub.tag
                                )))
                            }
                        }
                    }
                    if legacy
                        && (exact
                            || source_text.is_some()
                            || !holding.call_numbers.is_empty()
                            || repo_lines.len() != 1)
                    {
                        return Err(KinforgeError::ImportExport(
                            "Conflicting legacy repository description marker".into(),
                        ));
                    }
                    if !exact && source_text.is_some() {
                        return Err(KinforgeError::ImportExport(
                            "Source text marker requires structured holding".into(),
                        ));
                    }
                    let existing = source_repositories.get_mut(&rec.xref_id);
                    if let Some(previous) = existing {
                        if previous.legacy
                            || legacy
                            || previous.exact != exact
                            || source_text.is_some()
                        {
                            return Err(KinforgeError::ImportExport(
                                "Conflicting repository holding markers".into(),
                            ));
                        }
                        if !exact {
                            let transcript = previous.text.get_or_insert_with(String::new);
                            transcript.push_str("\n\n");
                            transcript.push_str(&value);
                            if let Some(note) = &holding.notes {
                                transcript.push_str("\nNOTE: ");
                                transcript.push_str(note);
                            }
                        }
                        previous.holdings.push(holding);
                    } else {
                        let text = if legacy {
                            holding.notes.clone()
                        } else if exact {
                            source_text
                        } else {
                            if let Some(note) = &holding.notes {
                                value.push_str("\nNOTE: ");
                                value.push_str(note);
                            }
                            Some(value)
                        };
                        source_repositories.insert(
                            rec.xref_id.clone(),
                            SourceRepositoryResolution {
                                primary: record.id.clone(),
                                holdings: if legacy { Vec::new() } else { vec![holding] },
                                text,
                                exact,
                                legacy,
                            },
                        );
                    }
                    used.insert(id);
                    i = end;
                    continue;
                };
                used.insert(id);
                resolved.push(GedcomLine {
                    level: line.level,
                    tag: line.tag.clone(),
                    value: Some(value),
                });
                i = end;
            } else {
                resolved.push(line.clone());
                i += 1;
            }
        }
        rec.lines = resolved;
    }
    for id in notes.keys() {
        if !used.contains(id) {
            return Err(KinforgeError::ImportExport(format!(
                "Unreferenced shared GEDCOM record {id}; retain original file"
            )));
        }
    }
    records.retain(|r| !matches!(r.tag.as_str(), "NOTE" | "REPO"));
    Ok(ResolvedSharedRecords {
        records,
        repositories: repositories
            .into_values()
            .map(|(_, record)| record)
            .collect(),
        source_repositories,
    })
}

fn import_gedcom_inner(content: &str, db: &Database) -> KinforgeResult<ImportStats> {
    let ResolvedSharedRecords {
        records,
        repositories,
        source_repositories,
    } = resolve_shared_records(parse_top_level(content)?)?;
    validate_record_fields(&records)?;
    for record in &repositories {
        db.insert_archival_repository(record)?;
    }
    let mut stats = ImportStats::default();

    // Map gedcom xref → internal ID for cross-references.
    let mut person_map: HashMap<String, PersonId> = HashMap::new();
    let mut source_map: HashMap<String, SourceId> = HashMap::new();

    // Pass 1: sources (resolve citations regardless of file record order)
    for rec in &records {
        if rec.tag == "SOUR" {
            let mut source = parse_source_record(rec)?;
            if let Some(resolution) = source_repositories.get(&rec.xref_id) {
                source.repository_id = Some(resolution.primary.clone());
                source.repository_holdings = resolution.holdings.clone();
                source.repository = resolution.text.clone();
            }
            if source_map
                .insert(rec.xref_id.clone(), source.id.clone())
                .is_some()
            {
                return Err(KinforgeError::ImportExport(format!(
                    "Duplicate source xref {}",
                    rec.xref_id
                )));
            }
            db.insert_source(&source)?;
            stats.sources += 1;
        }
    }

    // Pass 2: individuals
    for rec in &records {
        if rec.tag == "INDI" {
            let (person, events) = parse_individual_record(rec)?;

            // Same names and years are not proof of identity. Preserve distinct
            // records for later reviewed deduplication; reject ambiguous xrefs.
            if person_map
                .insert(rec.xref_id.clone(), person.id.clone())
                .is_some()
            {
                return Err(KinforgeError::ImportExport(format!(
                    "Duplicate individual xref {}",
                    rec.xref_id
                )));
            }
            db.insert_person(&person)?;
            stats.people += 1;

            insert_pending_events(db, events, &source_map, &mut stats)?;
        }
    }

    // Resolve explicit reciprocal links and pedigree before creating any family edges.
    let pedigrees = resolve_pedigrees(&records, &person_map)?;
    let (adoptions, adoption_events) = resolve_adoptions(&records, &person_map, &pedigrees)?;
    insert_pending_events(db, adoption_events, &source_map, &mut stats)?;
    let mut standard_relationships = Vec::new();
    // Pass 3: family records → relationships
    for rec in &records {
        if rec.tag == "FAM" {
            let rels = parse_family_record(rec, &person_map, &pedigrees, &adoptions)?;
            let partners = rels
                .iter()
                .find(|r| r.rel_type == RelationshipType::Spouse)
                .map(|r| (r.person1_id.clone(), r.person2_id.clone()));
            standard_relationships.extend(rels);
            let mut events = Vec::new();
            for (i, line) in
                rec.lines.iter().enumerate().filter(|(_, l)| {
                    l.level == 1 && matches!(l.tag.as_str(), "MARR" | "DIV" | "DIVF")
                })
            {
                let (person, partner) = partners.as_ref().ok_or_else(|| {
                    KinforgeError::ImportExport(format!(
                        "Family {} event requires both participants",
                        rec.xref_id
                    ))
                })?;
                let end = rec
                    .lines
                    .iter()
                    .enumerate()
                    .skip(i + 1)
                    .find(|(_, l)| l.level <= 1)
                    .map(|(j, _)| j)
                    .unwrap_or(rec.lines.len());
                let kind = gedcom_tag_to_event_type(&line.tag).ok_or_else(|| {
                    KinforgeError::ImportExport("Unsupported family event".into())
                })?;
                let mut pending =
                    parse_event_sublines(kind, person.clone(), &rec.lines[i + 1..end])?;
                pending.event.description = event_description(&rec.lines, i);
                pending.event.partner_id = Some(partner.clone());
                events.push(pending);
            }
            insert_pending_events(db, events, &source_map, &mut stats)?;
        }
    }

    let relationships =
        resolve_relationship_extensions(&records, &person_map, standard_relationships)?;
    for rel in relationships {
        db.insert_relationship(&rel)?;
        stats.relationships += 1;
    }
    Ok(stats)
}

// ── GEDCOM record / line structures ──────────────────────────────────────────

#[derive(Debug)]
struct GedcomRecord {
    /// Xref identifier without @, e.g. "I1"
    xref_id: String,
    /// Tag, e.g. "INDI", "FAM", "SOUR"
    tag: String,
    root_value: Option<String>,
    /// All lines belonging to this record (level ≥ 0)
    lines: Vec<GedcomLine>,
}

#[derive(Debug, Clone)]
struct GedcomLine {
    level: u8,
    tag: String,
    value: Option<String>,
}

// ── Top-level parser ──────────────────────────────────────────────────────────

fn parse_top_level(content: &str) -> KinforgeResult<Vec<GedcomRecord>> {
    let mut records: Vec<GedcomRecord> = Vec::new();
    let mut current: Option<GedcomRecord> = None;
    let mut counter = 0u32;
    let mut saw_head = false;
    let mut saw_trailer = false;
    let mut previous_level = 0u8;
    let mut header_section = String::new();
    let mut header_version = None;
    let mut header_charset = None;
    let mut header_form = false;
    let mut header_submitter = None;

    for raw in content.strip_prefix('\u{feff}').unwrap_or(content).lines() {
        let line_str = raw.trim_start();
        if line_str.is_empty() {
            continue;
        }
        let gl = parse_line(line_str)?;
        if saw_trailer || gl.tag.is_empty() || gl.level > previous_level.saturating_add(1) {
            return Err(KinforgeError::ImportExport(
                "Malformed GEDCOM structure".into(),
            ));
        }
        if !saw_head {
            if gl.level != 0 || gl.tag != "HEAD" || gl.xref_id.is_some() {
                return Err(KinforgeError::ImportExport("Missing GEDCOM header".into()));
            }
            saw_head = true;
            continue;
        }
        previous_level = gl.level;
        if gl.level == 0 && gl.tag == "HEAD" {
            return Err(KinforgeError::ImportExport(
                "Duplicate GEDCOM header".into(),
            ));
        }
        if gl.level == 0 && gl.tag == "TRLR" {
            if gl.xref_id.is_some() || gl.value.is_some() {
                return Err(KinforgeError::ImportExport("Invalid TRLR record".into()));
            }
            saw_trailer = true;
        }

        if gl.level == 0 {
            if let Some(rec) = current.take() {
                records.push(rec);
            }
            if gl.tag == "HEAD" || gl.tag == "TRLR" {
                continue;
            }
            // value field on a level-0 line is the tag (xref comes first)
            counter += 1;
            let xref = gl.xref_id.unwrap_or_else(|| format!("AUTO{}", counter));
            let tag = gl.tag;
            current = Some(GedcomRecord {
                xref_id: xref,
                tag,
                root_value: gl.value,
                lines: Vec::new(),
            });
        } else if current.is_none() && records.is_empty() {
            // HEAD.SOUR.VERS is the producing application version, not GEDCOM's.
            if gl.level == 1 {
                header_section = gl.tag.clone();
            }
            if gl.level == 2 && header_section == "GEDC" && gl.tag == "VERS" {
                let version = gl.value.as_deref().unwrap_or_default().trim();
                if !matches!(version, "5.5" | "5.5.1")
                    || header_version.replace(version.to_owned()).is_some()
                {
                    return Err(KinforgeError::ImportExport(format!(
                        "Unsupported or repeated GEDCOM version {version:?}; expected 5.5 or 5.5.1"
                    )));
                }
            }
            if gl.level == 2 && header_section == "GEDC" && gl.tag == "FORM" {
                if header_form || gl.value.as_deref().map(str::trim) != Some("LINEAGE-LINKED") {
                    return Err(KinforgeError::ImportExport(
                        "Unsupported or repeated GEDCOM FORM".into(),
                    ));
                }
                header_form = true;
            }
            if gl.level == 1 && gl.tag == "SUBM" {
                let id = extract_xref(gl.value.as_deref()).ok_or_else(|| {
                    KinforgeError::ImportExport("Invalid header submitter reference".into())
                })?;
                if header_submitter.replace(id).is_some() {
                    return Err(KinforgeError::ImportExport(
                        "Repeated header submitter".into(),
                    ));
                }
            }
            if gl.level == 1 && gl.tag == "CHAR" {
                let charset = gl
                    .value
                    .as_deref()
                    .unwrap_or_default()
                    .trim()
                    .to_ascii_uppercase();
                if !matches!(charset.as_str(), "UTF-8" | "ASCII")
                    || header_charset.replace(charset.clone()).is_some()
                {
                    return Err(KinforgeError::ImportExport(format!("Unsupported or repeated GEDCOM character encoding {charset:?}; convert to UTF-8 first")));
                }
            }
        } else if let Some(ref mut rec) = current {
            rec.lines.push(GedcomLine {
                level: gl.level,
                tag: gl.tag,
                value: gl.value,
            });
        }
    }
    if header_charset.as_deref() == Some("ASCII")
        && !content
            .strip_prefix('\u{feff}')
            .unwrap_or(content)
            .is_ascii()
    {
        return Err(KinforgeError::ImportExport(
            "GEDCOM declares ASCII but contains non-ASCII text".into(),
        ));
    }
    if !saw_head || !saw_trailer {
        return Err(KinforgeError::ImportExport(
            "Incomplete GEDCOM: missing HEAD or TRLR".into(),
        ));
    }
    if let Some(rec) = current {
        records.push(rec);
    }
    // A header-only submitter is transmission metadata, not a genealogical person.
    // Only the simple name-only form is currently representable as envelope metadata.
    if let Some(id) = header_submitter {
        let matches: Vec<_> = records
            .iter()
            .enumerate()
            .filter(|(_, r)| r.xref_id == id)
            .collect();
        if matches.len() != 1 {
            return Err(KinforgeError::ImportExport(
                "Missing or ambiguous header submitter".into(),
            ));
        }
        let (index, record) = matches[0];
        if record.tag != "SUBM"
            || record.root_value.is_some()
            || record.lines.len() != 1
            || record.lines[0].level != 1
            || record.lines[0].tag != "NAME"
            || record.lines[0]
                .value
                .as_deref()
                .is_none_or(|v| v.trim().is_empty())
        {
            return Err(KinforgeError::ImportExport(
                "Unsupported submitter metadata; retain the original file".into(),
            ));
        }
        if records.iter().any(|r| {
            r.lines
                .iter()
                .any(|l| extract_xref(l.value.as_deref()).as_deref() == Some(id.as_str()))
        }) {
            return Err(KinforgeError::ImportExport(
                "Submitter is referenced by genealogy records".into(),
            ));
        }
        records.remove(index);
    }
    Ok(records)
}

// Raw parse output before xref/tag are separated for level-0 lines.
struct RawLine {
    level: u8,
    xref_id: Option<String>,
    tag: String,
    value: Option<String>,
}

fn parse_line(s: &str) -> KinforgeResult<RawLine> {
    let mut parts = s.splitn(3, ' ');
    let level_str = parts.next().unwrap_or("0");
    let level: u8 = level_str
        .parse()
        .map_err(|_| KinforgeError::ImportExport(format!("Bad GEDCOM level: {}", level_str)))?;

    let second = parts.next().unwrap_or("");
    let rest = parts.next();

    // Level-0 lines: `0 @XREF@ TAG [value]`
    if level == 0 && second.starts_with('@') && second.ends_with('@') {
        let xref = second[1..second.len() - 1].to_string();
        let (tag, value) = rest
            .unwrap_or_default()
            .split_once(' ')
            .map_or((rest.unwrap_or_default(), None), |(tag, value)| {
                (tag, Some(value.to_owned()))
            });
        let tag = tag.to_owned();
        return Ok(RawLine {
            level,
            xref_id: Some(xref),
            tag,
            value,
        });
    }

    // Normal lines: `N TAG [value]`
    let tag = second.to_string();
    // Only the first separator is structural. Preserve literal value whitespace,
    // especially continuation text and diplomatic transcriptions.
    let value = rest.map(str::to_owned);
    Ok(RawLine {
        level,
        xref_id: None,
        tag,
        value,
    })
}

// ── Individual parser ─────────────────────────────────────────────────────────

enum CitationSource {
    Reference(String),
    Inline(String),
}

struct PendingCitation {
    source: CitationSource,
    page: Option<String>,
    confidence: Option<ConfidenceLevel>,
    notes: Option<String>,
}

struct PendingEvent {
    event: Event,
    pending_place: Option<String>,
    citations: Vec<PendingCitation>,
}

fn append_text(slot: &mut Option<String>, value: &str, newline: bool) {
    let previously_present = slot.is_some();
    let text = slot.get_or_insert_with(String::new);
    if newline && previously_present {
        text.push('\n');
    }
    text.push_str(value);
}

fn multiline_value(lines: &[GedcomLine], start: usize) -> String {
    let line = &lines[start];
    let mut value = line.value.clone().unwrap_or_default();
    for next in &lines[start + 1..] {
        if next.level <= line.level {
            break;
        }
        if next.level == line.level + 1 {
            match next.tag.as_str() {
                "CONT" => {
                    value.push('\n');
                    value.push_str(next.value.as_deref().unwrap_or_default());
                }
                "CONC" => value.push_str(next.value.as_deref().unwrap_or_default()),
                _ => {}
            }
        }
    }
    value.replace("@@", "@")
}

fn parse_event_citation(sub: &[GedcomLine], start: usize) -> KinforgeResult<PendingCitation> {
    let raw = sub[start].value.as_deref().unwrap_or_default();
    let source = if let Some(xref) = extract_xref(Some(raw)) {
        CitationSource::Reference(xref)
    } else if (raw.starts_with('@') && !raw.starts_with("@@")) || raw.trim().is_empty() {
        return Err(KinforgeError::ImportExport(
            "Invalid event citation source".into(),
        ));
    } else {
        CitationSource::Inline(multiline_value(sub, start))
    };
    let mut result = PendingCitation {
        source,
        page: None,
        confidence: None,
        notes: None,
    };
    let mut explicit_confidence = None;
    let mut seen = std::collections::HashSet::new();
    for (i, line) in sub.iter().enumerate().skip(start + 1) {
        if line.level <= 2 {
            break;
        }
        if line.level == 3
            && matches!(line.tag.as_str(), "PAGE" | "QUAY" | "_KF_CONFIDENCE")
            && !seen.insert(line.tag.as_str())
        {
            return Err(KinforgeError::ImportExport(format!(
                "Repeated citation {}",
                line.tag
            )));
        }
        match (line.level, line.tag.as_str()) {
            (3, "PAGE") => result.page = Some(multiline_value(sub, i)),
            (3, "NOTE") => append_text(&mut result.notes, &multiline_value(sub, i), true),
            (4, "TEXT") => append_text(&mut result.notes, &multiline_value(sub, i), true),
            (3, "QUAY") => {
                let value = line.value.as_deref().unwrap_or_default();
                result.confidence = Some(match value {
                    "0" => ConfidenceLevel::Unreliable,
                    "1" => ConfidenceLevel::Questionable,
                    "2" => ConfidenceLevel::Secondary,
                    "3" => ConfidenceLevel::Direct,
                    _ => {
                        return Err(KinforgeError::ImportExport(format!(
                            "Unsupported citation QUAY {value}"
                        )))
                    }
                });
            }
            (3, "_KF_CONFIDENCE") => {
                explicit_confidence = Some(
                    line.value
                        .as_deref()
                        .unwrap_or_default()
                        .parse::<ConfidenceLevel>()?,
                );
            }
            _ => {}
        }
    }
    if explicit_confidence.is_some() {
        result.confidence = explicit_confidence;
    }
    Ok(result)
}

fn parse_individual_record(rec: &GedcomRecord) -> KinforgeResult<(Person, Vec<PendingEvent>)> {
    let mut person = Person::new(Sex::Unknown);
    let mut events: Vec<PendingEvent> = Vec::new();

    let mut i = 0usize;
    while i < rec.lines.len() {
        let line = &rec.lines[i];
        if line.level == 1 {
            match line.tag.as_str() {
                "SEX" => {
                    person.sex = match line.value.as_deref().map(str::trim) {
                        Some("M") => Sex::Male,
                        Some("F") => Sex::Female,
                        Some("U") | None | Some("") => Sex::Unknown,
                        Some(value) => {
                            return Err(KinforgeError::ImportExport(format!(
                                "Unsupported GEDCOM SEX {value:?}; retain the original file"
                            )))
                        }
                    };
                }
                "NAME" => {
                    let mut name = parse_gedcom_name(&multiline_value(&rec.lines, i));
                    let mut seen = std::collections::HashSet::new();
                    for (j, field) in rec.lines.iter().enumerate().skip(i + 1) {
                        if field.level <= line.level {
                            break;
                        }
                        if field.level != 2 {
                            continue;
                        }
                        if matches!(
                            field.tag.as_str(),
                            "GIVN" | "SURN" | "NPFX" | "NSFX" | "TYPE"
                        ) && !seen.insert(field.tag.as_str())
                        {
                            return Err(KinforgeError::ImportExport(format!(
                                "Repeated name field {}",
                                field.tag
                            )));
                        }
                        let value = multiline_value(&rec.lines, j);
                        let component = Some(value.clone());
                        match field.tag.as_str() {
                            "GIVN" => name.given = component,
                            "SURN" => name.surname = component,
                            "NPFX" => name.prefix = component,
                            "NSFX" => name.suffix = component,
                            "TYPE" => name.name_type = value.trim().parse()?,
                            _ => {}
                        }
                    }
                    person.names.push(name);
                }
                "NOTE" => {
                    append_text(&mut person.notes, &multiline_value(&rec.lines, i), true);
                }
                tag => {
                    if let Some(etype) = gedcom_tag_to_event_type(tag) {
                        // Collect sub-lines for this event
                        let sub_start = i + 1;
                        let mut sub_end = sub_start;
                        while sub_end < rec.lines.len() && rec.lines[sub_end].level > 1 {
                            sub_end += 1;
                        }
                        let sub = &rec.lines[sub_start..sub_end];
                        let mut pe = parse_event_sublines(etype, person.id.clone(), sub)?;
                        pe.event.description = event_description(&rec.lines, i);
                        events.push(pe);
                        i = sub_end;
                        continue;
                    }
                }
            }
        }
        i += 1;
    }
    Ok((person, events))
}

fn event_description(lines: &[GedcomLine], index: usize) -> Option<String> {
    let value = multiline_value(lines, index);
    if value.is_empty() && lines[index].value.is_none() {
        None
    } else {
        Some(value)
    }
}

fn parse_event_sublines(
    etype: EventType,
    person_id: PersonId,
    sub: &[GedcomLine],
) -> KinforgeResult<PendingEvent> {
    let mut event = Event::new(etype, person_id);
    let mut pending_place: Option<String> = None;
    let mut citations = Vec::new();
    let mut seen_type = false;
    let mut seen_date = false;
    let mut seen_place = false;

    for (i, line) in sub.iter().enumerate() {
        if line.level == 2 {
            match line.tag.as_str() {
                "TYPE" => {
                    if seen_type || !matches!(event.event_type, EventType::Other(_)) {
                        return Err(KinforgeError::ImportExport(
                            "Repeated or unsupported event TYPE".into(),
                        ));
                    }
                    seen_type = true;
                    let label = multiline_value(sub, i);
                    if label.trim().is_empty() {
                        return Err(KinforgeError::ImportExport("Empty event TYPE".into()));
                    }
                    event.event_type = EventType::Other(label);
                }
                "DATE" => {
                    if seen_date {
                        return Err(KinforgeError::ImportExport("Repeated event DATE".into()));
                    }
                    seen_date = true;
                    event.date = parse_gedcom_date(line.value.as_deref().unwrap_or_default());
                }
                "PLAC" => {
                    if seen_place {
                        return Err(KinforgeError::ImportExport("Repeated event PLAC".into()));
                    }
                    seen_place = true;
                    pending_place = Some(multiline_value(sub, i));
                }
                "NOTE" => {
                    append_text(&mut event.notes, &multiline_value(sub, i), true);
                }
                "SOUR" => citations.push(parse_event_citation(sub, i)?),
                _ => {}
            }
        }
    }
    Ok(PendingEvent {
        event,
        pending_place,
        citations,
    })
}

fn parse_gedcom_date(s: &str) -> Option<EventDate> {
    let value = s.trim();
    // The typed parser accepts only complete dates. Preserve all other original
    // expressions, including partial dates, calendars and uncertain wording.
    parse_complete_gedcom_date(value).or_else(|| {
        if value.is_empty() {
            None
        } else {
            Some(EventDate::Verbatim(s.to_owned()))
        }
    })
}

fn parse_complete_gedcom_date(s: &str) -> Option<EventDate> {
    let s = s.trim();
    if s.is_empty() || s == "UNKNOWN" {
        return Some(EventDate::Unknown);
    }

    let (prefix, date_str) = if let Some(rest) = s.strip_prefix("ABT ") {
        ("abt", rest.trim())
    } else if let Some(rest) = s.strip_prefix("BEF ") {
        ("bef", rest.trim())
    } else if let Some(rest) = s.strip_prefix("AFT ") {
        ("aft", rest.trim())
    } else if let Some(rest) = s.strip_prefix("BET ") {
        let parts: Vec<&str> = rest.splitn(2, " AND ").collect();
        if parts.len() == 2 {
            let d1 = parse_gedcom_date_value(parts[0].trim())?;
            let d2 = parse_gedcom_date_value(parts[1].trim())?;
            return if d1 <= d2 {
                Some(EventDate::Between(d1, d2))
            } else {
                None
            };
        }
        return None;
    } else {
        ("exact", s)
    };

    let d = parse_gedcom_date_value(date_str)?;
    match prefix {
        "abt" => Some(EventDate::Approximate(d)),
        "bef" => Some(EventDate::Before(d)),
        "aft" => Some(EventDate::After(d)),
        _ => Some(EventDate::Exact(d)),
    }
}

fn parse_gedcom_date_value(s: &str) -> Option<CivilDate> {
    // Accept a complete day/month/year only; never assume missing precision.
    let parts: Vec<&str> = s.split_whitespace().collect();
    match parts.as_slice() {
        [day, month, year] => {
            let m = month_abbr_to_num(month)?;
            let d: u32 = day.parse().ok()?;
            if year.is_empty() || year.len() > 4 || !year.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            let y: i32 = year.parse().ok()?;
            if y < 1 {
                return None;
            }
            CivilDate::from_ymd_opt(y, m, d)
        }
        _ => None,
    }
}

fn month_abbr_to_num(s: &str) -> Option<u32> {
    match s.to_uppercase().as_str() {
        "JAN" => Some(1),
        "FEB" => Some(2),
        "MAR" => Some(3),
        "APR" => Some(4),
        "MAY" => Some(5),
        "JUN" => Some(6),
        "JUL" => Some(7),
        "AUG" => Some(8),
        "SEP" => Some(9),
        "OCT" => Some(10),
        "NOV" => Some(11),
        "DEC" => Some(12),
        _ => None,
    }
}

fn gedcom_tag_to_event_type(tag: &str) -> Option<EventType> {
    match tag {
        "BIRT" => Some(EventType::Birth),
        "DEAT" => Some(EventType::Death),
        "MARR" => Some(EventType::Marriage),
        "DIV" => Some(EventType::Divorce),
        "DIVF" => Some(EventType::DivorceFiled),
        "BURI" => Some(EventType::Burial),
        "BAPT" | "BAPM" => Some(EventType::Baptism),
        "CHR" => Some(EventType::Christening),
        "CHRA" => Some(EventType::AdultChristening),
        "RESI" => Some(EventType::Residence),
        "OCCU" => Some(EventType::Occupation),
        "EDUC" => Some(EventType::Education),
        "MILI" => Some(EventType::Military),
        "NATU" => Some(EventType::Naturalization),
        "CENS" => Some(EventType::Census),
        "EMIG" => Some(EventType::Emigration),
        "IMMI" => Some(EventType::Immigration),
        "EVEN" => Some(EventType::Other("Event".to_string())),
        _ => None,
    }
}

fn parse_gedcom_name(val: &str) -> PersonName {
    // Format: "Given /Surname/ Suffix" or "Given Surname" or "/Surname/"
    if val.contains('/') {
        let slash1 = val.find('/').unwrap();
        let slash2 = val.rfind('/').unwrap();
        let surname = if slash2 > slash1 + 1 {
            Some(val[slash1 + 1..slash2].trim().to_string())
        } else {
            None
        }
        .filter(|s| !s.is_empty());

        let given = val[..slash1].trim();
        let given = if given.is_empty() {
            None
        } else {
            Some(given.to_string())
        };

        PersonName {
            given,
            surname,
            name_type: NameType::Birth,
            prefix: None,
            suffix: if slash2 > slash1 {
                let suffix = val[slash2 + 1..].trim();
                (!suffix.is_empty()).then(|| suffix.to_owned())
            } else {
                None
            },
        }
    } else {
        let trimmed = val.trim().to_string();
        if trimmed.is_empty() {
            PersonName {
                given: None,
                surname: None,
                name_type: NameType::Birth,
                prefix: None,
                suffix: None,
            }
        } else {
            PersonName {
                given: Some(trimmed),
                surname: None,
                name_type: NameType::Birth,
                prefix: None,
                suffix: None,
            }
        }
    }
}

// ── Source parser ─────────────────────────────────────────────────────────────

fn parse_source_record(rec: &GedcomRecord) -> KinforgeResult<Source> {
    let mut source = Source::new("Untitled Source");
    for (i, line) in rec.lines.iter().enumerate() {
        if line.level == 1 {
            match line.tag.as_str() {
                "TITL" => {
                    source.title = multiline_value(&rec.lines, i);
                }
                "AUTH" => {
                    source.author = Some(multiline_value(&rec.lines, i));
                }
                "PUBL" => {
                    source.publication = Some(multiline_value(&rec.lines, i));
                }
                "NOTE" => {
                    append_text(&mut source.notes, &multiline_value(&rec.lines, i), true);
                }
                "DATE" | "_KF_YEAR" => {
                    if let Some(value) = &line.value {
                        match value.trim().parse::<i32>() {
                            Ok(year) => source.year = Some(year),
                            Err(_) => append_text(
                                &mut source.notes,
                                &format!("GEDCOM source date: {value}"),
                                true,
                            ),
                        }
                    }
                }
                "REPO" => {
                    let mut repository = multiline_value(&rec.lines, i);
                    for (j, sub) in rec
                        .lines
                        .iter()
                        .enumerate()
                        .skip(i + 1)
                        .take_while(|(_, l)| l.level > 1)
                    {
                        if sub.level == 2 && sub.tag == "NOTE" {
                            if !repository.is_empty() {
                                repository.push('\n');
                            }
                            repository.push_str(&multiline_value(&rec.lines, j));
                        }
                    }
                    source.repository = Some(repository);
                }
                _ => {}
            }
        }
    }
    Ok(source)
}

// ── Family record parser ──────────────────────────────────────────────────────

type Pedigrees = HashMap<(String, PersonId), RelationshipType>;

fn resolve_pedigrees(
    records: &[GedcomRecord],
    people: &HashMap<String, PersonId>,
) -> KinforgeResult<Pedigrees> {
    let mut families = HashMap::new();
    for rec in records.iter().filter(|r| r.tag == "FAM") {
        if families.insert(rec.xref_id.as_str(), rec).is_some() {
            return Err(KinforgeError::ImportExport(format!(
                "Duplicate family reference {}",
                rec.xref_id
            )));
        }
    }
    let mut result = HashMap::new();
    for rec in records.iter().filter(|r| r.tag == "INDI") {
        let person = people
            .get(&rec.xref_id)
            .ok_or_else(|| KinforgeError::ImportExport("Missing individual mapping".into()))?;
        for (i, line) in rec
            .lines
            .iter()
            .enumerate()
            .filter(|(_, l)| l.level == 1 && matches!(l.tag.as_str(), "FAMC" | "FAMS"))
        {
            let xref = extract_xref(line.value.as_deref()).ok_or_else(|| {
                KinforgeError::ImportExport("Invalid individual family reference".into())
            })?;
            let family = families.get(xref.as_str()).ok_or_else(|| {
                KinforgeError::ImportExport(format!(
                    "Unresolved individual family reference {xref}"
                ))
            })?;
            let child = line.tag == "FAMC";
            let reciprocal = family.lines.iter().any(|l| {
                l.level == 1
                    && (if child {
                        l.tag == "CHIL"
                    } else {
                        matches!(l.tag.as_str(), "HUSB" | "WIFE")
                    })
                    && extract_xref(l.value.as_deref()).as_deref() == Some(rec.xref_id.as_str())
            });
            if !reciprocal {
                return Err(KinforgeError::ImportExport(format!(
                    "Inconsistent {} reference to {xref}",
                    line.tag
                )));
            }
            if !child {
                continue;
            }
            let mut kind = None;
            for sub in rec.lines.iter().skip(i + 1).take_while(|l| l.level > 1) {
                if sub.level == 2
                    && sub.tag == "STAT"
                    && !sub
                        .value
                        .as_deref()
                        .unwrap_or_default()
                        .trim()
                        .eq_ignore_ascii_case("proven")
                {
                    return Err(KinforgeError::ImportExport(
                        "Uncertain or disputed family link requires evidence-aware import".into(),
                    ));
                }
                if sub.level != 2 || sub.tag != "PEDI" {
                    continue;
                }
                let next = match sub.value.as_deref().unwrap_or_default().trim().to_ascii_lowercase().as_str() {
                    "birth" => RelationshipType::ParentChild,
                    "adopted" => RelationshipType::AdoptiveParent,
                    "foster" => RelationshipType::Foster,
                    other => return Err(KinforgeError::ImportExport(format!("Unsupported child pedigree {other:?}; refusing to infer biological parentage"))),
                };
                if kind.replace(next).is_some() {
                    return Err(KinforgeError::ImportExport(
                        "Repeated PEDI classification".into(),
                    ));
                }
            }
            let key = (xref, person.clone());
            if let Some(kind) = kind {
                if let Some(previous) = result.insert(key, kind.clone()) {
                    if previous != kind {
                        return Err(KinforgeError::ImportExport(
                            "Conflicting child pedigree classifications".into(),
                        ));
                    }
                }
            }
        }
    }
    Ok(result)
}

type AdoptionParents = HashMap<(String, PersonId), Vec<PersonId>>;

fn resolve_adoptions(
    records: &[GedcomRecord],
    people: &HashMap<String, PersonId>,
    pedigrees: &Pedigrees,
) -> KinforgeResult<(AdoptionParents, Vec<PendingEvent>)> {
    let families: HashMap<_, _> = records
        .iter()
        .filter(|r| r.tag == "FAM")
        .map(|r| (r.xref_id.as_str(), r))
        .collect();
    let mut adoptions = HashMap::<(String, PersonId), Vec<PersonId>>::new();
    let mut events = Vec::new();
    for rec in records.iter().filter(|r| r.tag == "INDI") {
        let child = people
            .get(&rec.xref_id)
            .ok_or_else(|| KinforgeError::ImportExport("Missing individual mapping".into()))?;
        for (i, _) in rec
            .lines
            .iter()
            .enumerate()
            .filter(|(_, l)| l.level == 1 && l.tag == "ADOP")
        {
            let end = rec
                .lines
                .iter()
                .enumerate()
                .skip(i + 1)
                .find(|(_, l)| l.level <= 1)
                .map(|(j, _)| j)
                .unwrap_or(rec.lines.len());
            let sub = &rec.lines[i + 1..end];
            let mut pending = parse_event_sublines(EventType::Adoption, child.clone(), sub)?;
            pending.event.description = event_description(&rec.lines, i);
            let links: Vec<_> = sub
                .iter()
                .enumerate()
                .filter(|(_, l)| l.level == 2 && l.tag == "FAMC")
                .collect();
            if links.len() > 1 {
                return Err(KinforgeError::ImportExport(
                    "Adoption contains multiple family pointers".into(),
                ));
            }
            if let Some((j, link)) = links.first() {
                let xref = extract_xref(link.value.as_deref()).ok_or_else(|| {
                    KinforgeError::ImportExport("Invalid adoption family pointer".into())
                })?;
                let family = families.get(xref.as_str()).ok_or_else(|| {
                    KinforgeError::ImportExport(format!("Unresolved adoption family {xref}"))
                })?;
                if !family.lines.iter().any(|l| {
                    l.level == 1
                        && l.tag == "CHIL"
                        && extract_xref(l.value.as_deref()).as_deref() == Some(rec.xref_id.as_str())
                }) {
                    return Err(KinforgeError::ImportExport(
                        "Adoption family does not list the child".into(),
                    ));
                }
                let selectors: Vec<_> = sub
                    .iter()
                    .skip(*j + 1)
                    .take_while(|l| l.level > 2)
                    .filter(|l| l.level == 3 && l.tag == "ADOP")
                    .collect();
                if selectors.len() > 1 {
                    return Err(KinforgeError::ImportExport(
                        "Multiple adoption parent selectors".into(),
                    ));
                }
                let roles: Vec<&str> = match selectors
                    .first()
                    .and_then(|l| l.value.as_deref())
                    .map(str::trim)
                {
                    Some("HUSB") => vec!["HUSB"],
                    Some("WIFE") => vec!["WIFE"],
                    Some("BOTH") => vec!["HUSB", "WIFE"],
                    None if selectors.is_empty() => {
                        let slots: Vec<_> = family
                            .lines
                            .iter()
                            .filter(|l| l.level == 1 && matches!(l.tag.as_str(), "HUSB" | "WIFE"))
                            .map(|l| l.tag.as_str())
                            .collect();
                        if slots.len() != 1 {
                            return Err(KinforgeError::ImportExport(
                                "Ambiguous adoption parent; explicit selector required".into(),
                            ));
                        }
                        slots
                    }
                    _ => {
                        return Err(KinforgeError::ImportExport(
                            "Unsupported adoption parent selector".into(),
                        ))
                    }
                };
                let mut selected = Vec::new();
                for role in roles {
                    let slots: Vec<_> = family
                        .lines
                        .iter()
                        .filter(|l| l.level == 1 && l.tag == role)
                        .collect();
                    if slots.len() != 1 {
                        return Err(KinforgeError::ImportExport(format!(
                            "Adoption requires one {role} pointer"
                        )));
                    }
                    let parent = resolve_family_person(slots[0], people)?;
                    if parent == *child || selected.contains(&parent) {
                        return Err(KinforgeError::ImportExport(
                            "Repeated adoption participant".into(),
                        ));
                    }
                    selected.push(parent);
                }
                let key = (xref, child.clone());
                if pedigrees
                    .get(&key)
                    .is_some_and(|kind| *kind != RelationshipType::AdoptiveParent)
                {
                    return Err(KinforgeError::ImportExport(
                        "Adoption contradicts explicit family pedigree".into(),
                    ));
                }
                pending.event.partner_id = selected.first().cloned();
                pending.event.additional_parent_id = selected.get(1).cloned();
                let known = adoptions.entry(key).or_default();
                for parent in selected {
                    if !known.contains(&parent) {
                        known.push(parent);
                    }
                }
            }
            events.push(pending);
        }
    }
    Ok((adoptions, events))
}

fn insert_pending_events(
    db: &Database,
    events: Vec<PendingEvent>,
    source_map: &HashMap<String, SourceId>,
    stats: &mut ImportStats,
) -> KinforgeResult<()> {
    for mut event in events {
        if let Some(ref place_name) = event.pending_place {
            let place = Place::new(place_name.clone());
            db.insert_place(&place)?;
            event.event.place_id = Some(place.id);
        }
        db.insert_event(&event.event)?;
        for pending in event.citations {
            let source_id = match pending.source {
                CitationSource::Reference(xref) => {
                    source_map.get(&xref).cloned().ok_or_else(|| {
                        KinforgeError::ImportExport(format!("Unresolved source reference {xref}"))
                    })?
                }
                CitationSource::Inline(description) => {
                    let source = Source::new(description);
                    db.insert_source(&source)?;
                    stats.sources += 1;
                    source.id
                }
            };
            let mut citation = Citation::new(source_id, event.event.id.clone());
            citation.page = pending.page;
            citation.confidence = pending.confidence.unwrap_or_default();
            citation.notes = pending.notes;
            db.insert_citation(&citation)?;
        }
        stats.events += 1;
    }
    Ok(())
}

fn parse_family_record(
    rec: &GedcomRecord,
    person_map: &HashMap<String, PersonId>,
    pedigrees: &Pedigrees,
    adoptions: &AdoptionParents,
) -> KinforgeResult<Vec<Relationship>> {
    let mut husb: Option<PersonId> = None;
    let mut wife: Option<PersonId> = None;
    let mut children: Vec<PersonId> = Vec::new();
    let mut rels: Vec<Relationship> = Vec::new();

    for line in &rec.lines {
        if line.level == 1 {
            match line.tag.as_str() {
                "HUSB" => {
                    if husb.is_some() {
                        return Err(KinforgeError::ImportExport(
                            "Multiple HUSB entries in a family".into(),
                        ));
                    }
                    husb = Some(resolve_family_person(line, person_map)?);
                }
                "WIFE" => {
                    if wife.is_some() {
                        return Err(KinforgeError::ImportExport(
                            "Multiple WIFE entries in a family".into(),
                        ));
                    }
                    wife = Some(resolve_family_person(line, person_map)?);
                }
                "CHIL" => {
                    let child = resolve_family_person(line, person_map)?;
                    if !children.contains(&child) {
                        children.push(child);
                    }
                }
                _ => {}
            }
        }
    }

    // Spouse relationship
    if let (Some(ref h), Some(ref w)) = (&husb, &wife) {
        rels.push(Relationship::new(
            RelationshipType::Spouse,
            h.clone(),
            w.clone(),
        ));
    }

    // Parent→child relationships
    let parents: Vec<&PersonId> = [husb.as_ref(), wife.as_ref()]
        .into_iter()
        .flatten()
        .collect();
    for child_id in &children {
        for parent_id in &parents {
            let key = (rec.xref_id.clone(), child_id.clone());
            let kind = if let Some(selected) = adoptions.get(&key) {
                if !selected.contains(parent_id) {
                    continue;
                }
                RelationshipType::AdoptiveParent
            } else {
                pedigrees
                    .get(&key)
                    .cloned()
                    .unwrap_or(RelationshipType::ParentChild)
            };
            rels.push(Relationship::new(
                kind,
                (*parent_id).clone(),
                child_id.clone(),
            ));
        }
    }

    Ok(rels)
}

fn resolve_family_person(
    line: &GedcomLine,
    person_map: &HashMap<String, PersonId>,
) -> KinforgeResult<PersonId> {
    let xref = extract_xref(line.value.as_deref()).ok_or_else(|| {
        KinforgeError::ImportExport(format!("Invalid family {} reference", line.tag))
    })?;
    person_map.get(&xref).cloned().ok_or_else(|| {
        KinforgeError::ImportExport(format!("Unresolved family person reference {xref}"))
    })
}

/// Extract the xref string from a `@XREF@` value.
fn extract_xref(val: Option<&str>) -> Option<String> {
    let v = val?.trim();
    if v.starts_with('@')
        && v.ends_with('@')
        && v.len() > 2
        && !v[1..v.len() - 1].contains('@')
        && !v[1..v.len() - 1].chars().any(char::is_whitespace)
    {
        Some(v[1..v.len() - 1].to_string())
    } else {
        None
    }
}

#[cfg(test)]
mod safety_tests {
    use super::*;

    #[test]
    fn standard_envelope_and_repository_note_round_trip() {
        let data=concat!("0 HEAD\n1 SOUR External\n1 SUBM @U1@\n1 GEDC\n2 VERS 5.5.1\n2 FORM LINEAGE-LINKED\n1 CHAR UTF-8\n",
            "0 @U1@ SUBM\n1 NAME Anonymous compiler\n0 @I1@ INDI\n1 NAME Test /Person/\n1 BIRT\n2 SOUR @S1@\n3 PAGE 7\n",
            "0 @S1@ SOUR\n1 TITL Register\n1 REPO\n2 NOTE Archive @@ shelf\n3 CONT folio 42\n1 _KF_YEAR 1837\n0 TRLR\n");
        let db = Database::open_in_memory().unwrap();
        import_gedcom(data, &db).unwrap();
        let check = |db: &Database| {
            assert_eq!(db.list_people().unwrap().len(), 1);
            let source = db.list_sources().unwrap().remove(0);
            assert_eq!(
                source.repository.as_deref(),
                Some("Archive @ shelf\nfolio 42")
            );
            assert_eq!(source.year, Some(1837));
        };
        check(&db);
        let mut output = Vec::new();
        super::super::export_gedcom(&db, &mut output).unwrap();
        let text = std::str::from_utf8(&output).unwrap();
        assert!(text.contains("1 SUBM @SUBMITTER@\n"));
        assert!(text.contains("0 @SUBMITTER@ SUBM\n1 NAME Not specified\n"));
        assert!(text.contains("1 REPO\n2 NOTE Archive @@ shelf\n3 CONT folio 42\n"));
        assert!(text.contains("1 _KF_YEAR 1837\n"));
        assert!(!text.contains("Anonymous compiler"));
        let restored = Database::open_in_memory().unwrap();
        import_gedcom(text, &restored).unwrap();
        check(&restored);
    }

    #[test]
    fn invalid_header_submitter_and_form_are_rejected_atomically() {
        for extra in [
            "1 SUBM @MISSING@\n",
            "1 GEDC\n2 VERS 5.5.1\n2 FORM INVALID\n",
            "1 GEDC\n2 FORM LINEAGE-LINKED\n2 FORM LINEAGE-LINKED\n",
            "1 SUBM @I1@\n",
        ] {
            let data = format!("0 HEAD\n{extra}0 @I1@ INDI\n1 NAME Test /Person/\n0 TRLR\n");
            let db = Database::open_in_memory().unwrap();
            assert!(import_gedcom(&data, &db).is_err(), "{data}");
            assert!(db.list_people().unwrap().is_empty());
        }
    }

    #[test]
    fn distinct_historical_event_types_and_calendar_expressions_round_trip() {
        let data = concat!(
            "0 HEAD\n0 @I1@ INDI\n1 BAPM\n2 DATE 12 JAN 999\n",
            "1 CHR\n2 DATE @#DFRENCH R@ 1 VEND 1\n1 CHRA\n2 DATE 15 MAR 44 B.C.\n",
            "0 @I2@ INDI\n0 @F1@ FAM\n1 HUSB @I1@\n1 WIFE @I2@\n",
            "1 DIVF\n2 DATE 1 JAN 1837\n1 DIV\n2 DATE 1 JAN 1838\n0 TRLR\n"
        );
        let db = Database::open_in_memory().unwrap();
        import_gedcom(data, &db).unwrap();
        let check = |db: &Database| {
            let events = db.list_all_events().unwrap();
            assert_eq!(events.len(), 5);
            let find = |kind| events.iter().find(|e| e.event_type == kind).unwrap();
            assert_eq!(
                find(EventType::Baptism).date,
                Some(EventDate::Exact(
                    CivilDate::from_ymd_opt(999, 1, 12).unwrap()
                ))
            );
            assert_eq!(
                find(EventType::Christening).date,
                Some(EventDate::Verbatim("@#DFRENCH R@ 1 VEND 1".into()))
            );
            assert_eq!(
                find(EventType::AdultChristening).date,
                Some(EventDate::Verbatim("15 MAR 44 B.C.".into()))
            );
            assert_eq!(
                find(EventType::DivorceFiled).date,
                Some(EventDate::Exact(
                    CivilDate::from_ymd_opt(1837, 1, 1).unwrap()
                ))
            );
            assert_eq!(
                find(EventType::Divorce).date,
                Some(EventDate::Exact(
                    CivilDate::from_ymd_opt(1838, 1, 1).unwrap()
                ))
            );
            assert_eq!(
                find(EventType::DivorceFiled).partner_id,
                find(EventType::Divorce).partner_id
            );
            assert!(find(EventType::DivorceFiled).partner_id.is_some());
        };
        check(&db);
        let mut gedcom = Vec::new();
        super::super::export_gedcom(&db, &mut gedcom).unwrap();
        let text = std::str::from_utf8(&gedcom).unwrap();
        for tag in ["1 BAPM", "1 CHR", "1 CHRA", "1 DIVF", "1 DIV"] {
            assert!(text.lines().any(|line| line == tag));
        }
        let restored = Database::open_in_memory().unwrap();
        import_gedcom(text, &restored).unwrap();
        check(&restored);
        let mut archive = Vec::new();
        crate::export_json(&db, &mut archive).unwrap();
        assert!(std::str::from_utf8(&archive).unwrap().contains("1.4.0"));
        let restored = Database::open_in_memory().unwrap();
        crate::import_json(&restored, &mut archive.as_slice()).unwrap();
        check(&restored);
    }

    #[test]
    fn shared_notes_repositories_and_attribute_values_survive_round_trip() {
        let data=concat!("0 HEAD\n1 GEDC\n2 VERS 5.5.1\n1 CHAR UTF-8\n",
            "0 @I1@ INDI\n1 NAME Johann /Meyer/\n1 NOTE @N1@\n",
            "1 OCCU Carpenter @@ guild\n2 CONC  member\n2 DATE 1837\n2 NOTE @N1@\n2 SOUR @S1@\n3 PAGE 42\n3 NOTE @N1@\n",
            "1 EVEN Estate inventory\n2 TYPE Probate\n2 DATE 1840\n",
            "0 @S1@ SOUR\n1 TITL Register\n1 REPO @R1@\n2 CALN L 10 Nr. 2257\n3 MEDI book\n1 NOTE @N1@\n",
            "0 @R1@ REPO\n1 NAME Archives\n1 ADDR Main Street\n2 CITY Kork\n2 CTRY Germany\n1 WWW https://example.invalid\n",
            "0 @N1@ NOTE First @@ transcription\n1 CONT   second line\n0 TRLR\n");
        let db = Database::open_in_memory().unwrap();
        import_gedcom(data, &db).unwrap();
        let check = |db: &Database| {
            let expected_note = Some("First @ transcription\n  second line");
            assert_eq!(db.list_people().unwrap()[0].notes.as_deref(), expected_note);
            let events = db.list_all_events().unwrap();
            let occ = events
                .iter()
                .find(|e| e.event_type == EventType::Occupation)
                .unwrap();
            assert_eq!(occ.description.as_deref(), Some("Carpenter @ guild member"));
            assert_eq!(occ.notes.as_deref(), expected_note);
            let custom = events
                .iter()
                .find(|e| e.event_type == EventType::Other("Probate".into()))
                .unwrap();
            assert_eq!(custom.description.as_deref(), Some("Estate inventory"));
            let sources = db.list_sources().unwrap();
            assert_eq!(sources[0].repository.as_deref(),Some("Archives\nADDR: Main Street\nCITY: Kork\nCTRY: Germany\nWWW: https://example.invalid\nCALN: L 10 Nr. 2257\nMEDI: book"));
            assert_eq!(sources[0].notes.as_deref(), expected_note);
            let citations = db.list_citations_for_event(&occ.id).unwrap();
            assert_eq!(citations[0].notes.as_deref(), expected_note);
            assert_eq!(citations[0].page.as_deref(), Some("42"));
        };
        check(&db);
        let mut gedcom = Vec::new();
        super::super::export_gedcom(&db, &mut gedcom).unwrap();
        let restored = Database::open_in_memory().unwrap();
        import_gedcom(std::str::from_utf8(&gedcom).unwrap(), &restored).unwrap();
        check(&restored);
        let mut archive = Vec::new();
        crate::export_json(&db, &mut archive).unwrap();
        assert!(std::str::from_utf8(&archive).unwrap().contains("1.11.0"));
        let restored = Database::open_in_memory().unwrap();
        crate::import_json(&restored, &mut archive.as_slice()).unwrap();
        check(&restored);
    }

    #[test]
    fn multiple_repository_holdings_preserve_call_number_associations_through_gedcom_and_native_archive(
    ) {
        let db = Database::open_in_memory().unwrap();
        let input=concat!("0 HEAD\n0 @R1@ REPO\n1 NAME Archive\n1 ADDR Street 1\n",
            "0 @R2@ REPO\n1 NAME Archive\n1 ADDR Street 2\n",
            "0 @S1@ SOUR\n1 TITL Register\n1 REPO @R1@\n2 CALN Shelf @@@@ 1\n3 MEDI book\n3 MEDI microfilm\n2 CALN Shelf 2\n3 MEDI digital\n2 NOTE Original note\n3 CONT second line\n",
            "1 REPO @R2@\n2 CALN R 12\n3 MEDI manuscript\n1 REPO @R1@\n2 CALN Additional holding\n0 TRLR\n");
        import_gedcom(input, &db).unwrap();
        let source = db.list_sources().unwrap().remove(0);
        let holdings = &source.repository_holdings;
        assert_eq!(holdings.len(), 3);
        assert_eq!(holdings[0].repository_id, holdings[2].repository_id);
        assert_ne!(holdings[0].repository_id, holdings[1].repository_id);
        assert_eq!(holdings[0].call_numbers[0].number, "Shelf @@ 1");
        assert_eq!(
            holdings[0].call_numbers[0].media_types,
            vec!["book", "microfilm"]
        );
        assert_eq!(holdings[0].call_numbers[1].media_types, vec!["digital"]);
        assert_eq!(
            holdings[0].notes.as_deref(),
            Some("Original note\nsecond line")
        );
        assert_eq!(holdings[1].call_numbers[0].number, "R 12");
        assert_eq!(holdings[2].call_numbers[0].number, "Additional holding");
        let mut gedcom = Vec::new();
        crate::export_gedcom(&db, &mut gedcom).unwrap();
        let text = std::str::from_utf8(&gedcom).unwrap();
        assert_eq!(
            text.lines().filter(|l| l.starts_with("1 REPO @")).count(),
            3
        );
        assert!(text.contains("3 MEDI book"));
        assert!(text.contains("3 _KF_MEDIA microfilm"));
        assert!(text.contains("3 _KF_MEDIA digital"));
        assert!(!text.contains("3 MEDI microfilm"));
        assert!(!text.contains("3 MEDI digital"));
        let mut medi_count = 0;
        for line in text.lines() {
            if line.starts_with("2 CALN") {
                medi_count = 0;
            }
            if line.starts_with("3 MEDI ") {
                medi_count += 1;
                assert_eq!(medi_count, 1);
            }
        }
        let restored = Database::open_in_memory().unwrap();
        import_gedcom(text, &restored).unwrap();
        let mut actual = restored.list_sources().unwrap().remove(0);
        assert_eq!(actual.repository, source.repository);
        for (expected, actual) in holdings.iter().zip(&mut actual.repository_holdings) {
            let mut repository = restored
                .get_archival_repository(&actual.repository_id)
                .unwrap();
            repository.id = expected.repository_id.clone();
            assert_eq!(
                repository,
                db.get_archival_repository(&expected.repository_id).unwrap()
            );
            actual.repository_id = expected.repository_id.clone();
            assert_eq!(actual, expected);
        }
        let person = Person::new(Sex::Unknown);
        db.insert_person(&person).unwrap();
        let event = Event::new(EventType::Birth, person.id.clone());
        db.insert_event(&event).unwrap();
        db.insert_citation(&Citation::new(source.id.clone(), event.id.clone()))
            .unwrap();
        let mut unrelated = RepositoryRecord::new("Unrelated archive");
        unrelated.provenance = "Other source".into();
        db.insert_archival_repository(&unrelated).unwrap();
        let selected =
            crate::json::SelectedArchive::snapshot(&db, std::slice::from_ref(&person.id)).unwrap();
        assert_eq!(selected.report().included.archival_repositories, 2);
        assert_eq!(selected.report().excluded.archival_repositories, 1);
        let dest = Database::open_in_memory().unwrap();
        selected.into_archive().merge_additive(&dest).unwrap();
        assert_eq!(dest.get_source(&source.id).unwrap(), source);
        assert!(dest.get_archival_repository(&unrelated.id).is_err());
        let mut bytes = Vec::new();
        crate::export_json(&db, &mut bytes).unwrap();
        assert!(std::str::from_utf8(&bytes).unwrap().contains("1.11.0"));
        let native = Database::open_in_memory().unwrap();
        crate::import_json(&native, &mut bytes.as_slice()).unwrap();
        assert_eq!(native.get_source(&source.id).unwrap(), source);
        let mut invalid: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        invalid["version"] = serde_json::json!("1.10.0");
        let rejected = Database::open_in_memory().unwrap();
        assert!(crate::import_json(
            &rejected,
            &mut serde_json::to_vec(&invalid).unwrap().as_slice()
        )
        .is_err());
        assert!(rejected.list_sources().unwrap().is_empty());
    }

    #[test]
    fn structured_repository_roundtrip_preserves_shared_links_contact_fields_and_verbatim_states() {
        let db = Database::open_in_memory().unwrap();
        let mut repo = RepositoryRecord::new("Archive @ town");
        repo.street_address = "Street 1\nSecond floor".into();
        repo.locality = "Locality".into();
        repo.region = "Region".into();
        repo.postal_code = "00123".into();
        repo.country = "Country".into();
        repo.telephone = "+1 555 0100".into();
        repo.email = "archive@example.invalid".into();
        repo.website = "https://example.invalid".into();
        repo.provenance = format!(
            "Published directory @ page 12\n{}",
            "long evidence ".repeat(40)
        );
        let mut other = repo.clone();
        other.id = RepositoryId::new();
        other.street_address = "Street 2".into();
        db.insert_archival_repository(&repo).unwrap();
        db.insert_archival_repository(&other).unwrap();
        for (title, text) in [
            ("A", Some("Original @ call number\nCALN: 12".to_owned())),
            ("B", None),
            ("C", Some(String::new())),
        ] {
            let mut source = Source::new(title);
            source.repository_id = Some(repo.id.clone());
            source.repository = text;
            db.insert_source(&source).unwrap();
        }
        let mut bytes = Vec::new();
        crate::export_gedcom(&db, &mut bytes).unwrap();
        let content = std::str::from_utf8(&bytes).unwrap();
        assert_eq!(
            content
                .lines()
                .filter(|line| line.ends_with("@ REPO"))
                .count(),
            2
        );
        assert!(content.contains("2 POST 00123"));
        let restored = Database::open_in_memory().unwrap();
        import_gedcom(content, &restored).unwrap();
        let sources = restored.list_sources().unwrap();
        assert_eq!(sources.len(), 3);
        assert!(sources
            .iter()
            .all(|s| s.repository_id == sources[0].repository_id));
        assert_eq!(
            sources[0].repository.as_deref(),
            Some("Original @ call number\nCALN: 12")
        );
        assert_eq!(sources[1].repository, None);
        assert_eq!(sources[2].repository.as_deref(), Some(""));
        let mut linked = restored
            .get_archival_repository(sources[0].repository_id.as_ref().unwrap())
            .unwrap();
        linked.id = repo.id.clone();
        assert_eq!(linked, repo);
        let mut unlinked = restored
            .list_archival_repositories()
            .unwrap()
            .into_iter()
            .find(|r| Some(&r.id) != sources[0].repository_id.as_ref())
            .unwrap();
        unlinked.id = other.id.clone();
        assert_eq!(unlinked, other);
    }

    #[test]
    fn standard_repository_pointers_keep_distinct_same_name_records_and_original_holdings() {
        let db = Database::open_in_memory().unwrap();
        let data = concat!("0 HEAD\n",
            "0 @S1@ SOUR\n1 TITL A\n1 REPO @R1@\n2 CALN Shelf 7\n3 MEDI book\n2 NOTE Source note\n",
            "0 @S2@ SOUR\n1 TITL B\n1 REPO @R1@\n2 CALN Shelf 8\n",
            "0 @S3@ SOUR\n1 TITL C\n1 REPO @R2@\n",
            "0 @R1@ REPO\n1 NAME Archive\n1 ADDR\n2 ADR1 Main Street\n2 ADR2 Second Floor\n2 CITY Town\n2 POST 00123\n1 FAX 5550101\n1 NOTE Catalog note\n",
            "0 @R2@ REPO\n1 NAME Archive\n1 ADDR Other Street\n0 TRLR\n");
        import_gedcom(data, &db).unwrap();
        let sources = db.list_sources().unwrap();
        assert_eq!(sources[0].repository_id, sources[1].repository_id);
        assert_ne!(sources[0].repository_id, sources[2].repository_id);
        assert!(sources[0]
            .repository
            .as_ref()
            .unwrap()
            .contains("CALN: Shelf 7\nMEDI: book\nNOTE: Source note"));
        assert!(sources[1]
            .repository
            .as_ref()
            .unwrap()
            .contains("CALN: Shelf 8"));
        let record = db
            .get_archival_repository(sources[0].repository_id.as_ref().unwrap())
            .unwrap();
        assert_eq!(record.street_address, "Main Street\nSecond Floor");
        assert_eq!(record.postal_code, "00123");
        assert!(record
            .provenance
            .contains("FAX: 5550101\nNOTE: Catalog note"));
        assert_eq!(db.list_archival_repositories().unwrap().len(), 2);
    }

    #[test]
    fn shared_record_resolution_errors_leave_existing_records_intact() {
        for data in [
            "0 HEAD\n0 @I1@ INDI\n1 NOTE @N1@\n0 @N1@ NOTE text\n1 SOUR @S1@\n0 TRLR\n",
            "0 HEAD\n0 @S1@ SOUR\n1 REPO @MISSING@\n0 TRLR\n",
            "0 HEAD\n0 @S1@ SOUR\n1 REPO @R1@\n0 @R1@ REPO\n1 NAME Archive\n1 OBJE @O1@\n0 TRLR\n",
            "0 HEAD\n0 @I1@ INDI\n1 NOTE @N1@\n0 @N1@ NOTE text\n0 @N1@ REPO\n1 NAME Archive\n0 TRLR\n",
            "0 HEAD\n0 @N1@ NOTE Unreferenced text\n0 TRLR\n",
            "0 HEAD\n0 @S1@ SOUR\n1 REPO @R1@\n2 _KF_VERBATIM Y\n1 REPO Archive\n0 @R1@ REPO\n1 NAME Archive\n0 TRLR\n",
            "0 HEAD\n0 @S1@ SOUR\n1 REPO @R1@\n2 _KF_VERBATIM Y\n2 CALN Shelf 1\n0 @R1@ REPO\n1 NAME Archive\n0 TRLR\n",
            "0 HEAD\n0 @R1@ REPO\n1 NAME Archive\n1 PHON 1\n1 PHON 2\n0 TRLR\n",
            "0 HEAD\n0 @R1@ REPO\n1 NAME Archive\n1 ADDR Street\n2 CONT Line\n3 CONT Unexpected\n0 TRLR\n",
        ] {
            let db=Database::open_in_memory().unwrap();
            let existing=Person::new(Sex::Unknown);
            db.insert_person(&existing).unwrap();
            assert!(import_gedcom(data,&db).is_err(),"{data}");
            assert_eq!(db.list_people().unwrap(),vec![existing]);
            assert!(db.list_sources().unwrap().is_empty());
            assert!(db.list_archival_repositories().unwrap().is_empty());
        }
    }

    #[test]
    fn explicit_empty_fields_and_unparsed_date_text_are_preserved() {
        let data = concat!(
            "0 HEAD\n0 @I1@ INDI\n1 NAME Test /Person/\n2 NPFX \n2 NSFX \n",
            "1 NOTE\n1 NOTE second\n1 OCCU \n2 DATE  @#DHEBREW@ 10 TSH 5600  \n2 NOTE \n",
            "1 EVEN\n2 TYPE No description\n2 DATE\n0 TRLR\n"
        );
        let db = Database::open_in_memory().unwrap();
        import_gedcom(data, &db).unwrap();
        let check = |db: &Database| {
            let person = db.list_people().unwrap().remove(0);
            assert_eq!(person.names[0].prefix.as_deref(), Some(""));
            assert_eq!(person.names[0].suffix.as_deref(), Some(""));
            assert_eq!(person.notes.as_deref(), Some("\nsecond"));
            let events = db.list_all_events().unwrap();
            let occupation = events
                .iter()
                .find(|e| e.event_type == EventType::Occupation)
                .unwrap();
            assert_eq!(occupation.description.as_deref(), Some(""));
            assert_eq!(occupation.notes.as_deref(), Some(""));
            assert_eq!(
                occupation.date,
                Some(EventDate::Verbatim(" @#DHEBREW@ 10 TSH 5600  ".into()))
            );
            let other = events
                .iter()
                .find(|e| matches!(e.event_type, EventType::Other(_)))
                .unwrap();
            assert_eq!(other.description, None);
            assert_eq!(other.date, Some(EventDate::Unknown));
        };
        check(&db);
        let mut gedcom = Vec::new();
        super::super::export_gedcom(&db, &mut gedcom).unwrap();
        let restored = Database::open_in_memory().unwrap();
        import_gedcom(std::str::from_utf8(&gedcom).unwrap(), &restored).unwrap();
        check(&restored);
        let invalid = "0 HEAD\n0 @I1@ INDI\n1 NAME Test /Person/\n1 SEX X\n0 TRLR\n";
        let empty = Database::open_in_memory().unwrap();
        assert!(import_gedcom(invalid, &empty).is_err());
        assert!(empty.list_people().unwrap().is_empty());
        let mut event = db.list_all_events().unwrap().remove(0);
        event.date = Some(EventDate::Verbatim("x".repeat(247)));
        db.update_event(&event).unwrap();
        assert!(super::super::export_gedcom(&db, &mut Vec::new()).is_err());
    }

    #[test]
    fn custom_event_labels_never_become_builtin_events() {
        let data=concat!("0 HEAD\n0 @I1@ INDI\n1 NAME Example /Person/\n",
            "1 BIRT\n2 DATE 1 JAN 1837\n1 EVEN\n2 TYPE Birth\n2 DATE 1838\n",
            "1 EVEN\n2 TYPE BIRT\n1 EVEN\n2 TYPE Adoption\n1 EVEN\n2 TYPE CHR\n1 EVEN\n2 TYPE  Probate  \n0 TRLR\n");
        let db = Database::open_in_memory().unwrap();
        import_gedcom(data, &db).unwrap();
        let check = |db: &Database| {
            let events = db.list_all_events().unwrap();
            assert_eq!(events.len(), 6);
            assert_eq!(
                events
                    .iter()
                    .filter(|e| e.event_type == EventType::Birth)
                    .count(),
                1
            );
            for label in ["Birth", "BIRT", "Adoption", "CHR", " Probate  "] {
                let event = events
                    .iter()
                    .find(|e| e.event_type == EventType::Other(label.into()))
                    .unwrap();
                assert_eq!(db.get_event(&event.id).unwrap(), *event);
                assert!(event.partner_id.is_none());
            }
        };
        check(&db);
        let mut custom = db
            .list_all_events()
            .unwrap()
            .into_iter()
            .find(|e| e.event_type == EventType::Other("Birth".into()))
            .unwrap();
        custom.notes = Some("Original classification, not a birth assertion".into());
        db.update_event(&custom).unwrap();
        assert_eq!(db.get_event(&custom.id).unwrap(), custom);
        let mut gedcom = Vec::new();
        super::super::export_gedcom(&db, &mut gedcom).unwrap();
        let restored = Database::open_in_memory().unwrap();
        import_gedcom(std::str::from_utf8(&gedcom).unwrap(), &restored).unwrap();
        check(&restored);
        let mut archive = Vec::new();
        crate::export_json(&db, &mut archive).unwrap();
        assert!(std::str::from_utf8(&archive)
            .unwrap()
            .contains("\"version\": \"1.5.0\""));
        let restored = Database::open_in_memory().unwrap();
        crate::import_json(&restored, &mut archive.as_slice()).unwrap();
        check(&restored);
        assert_eq!(restored.get_event(&custom.id).unwrap(), custom);
    }

    #[test]
    fn custom_events_and_extended_relationships_round_trip_without_losing_notes() {
        let db = Database::open_in_memory().unwrap();
        let a = Person::new(Sex::Male);
        let b = Person::new(Sex::Female);
        db.insert_person(&a).unwrap();
        db.insert_person(&b).unwrap();
        let label = "Probate / estate review ".repeat(18);
        let mut event = Event::new(EventType::Other(label.clone()), a.id.clone());
        event.notes = Some("Original record".into());
        db.insert_event(&event).unwrap();
        let mut expected = Vec::new();
        for (kind, note) in [
            (RelationshipType::Spouse, "Marriage register"),
            (RelationshipType::Spouse, "Independent second source"),
            (RelationshipType::Sibling, "Sibling note"),
            (
                RelationshipType::HalfSibling,
                "Conflicting sibling hypothesis",
            ),
            (RelationshipType::StepParent, "Step parent"),
            (RelationshipType::Godparent, "Baptism witness"),
            (RelationshipType::Foster, "Foster relation"),
        ] {
            let mut rel = Relationship::new(kind, a.id.clone(), b.id.clone());
            rel.notes = Some(format!("{note}\n  preserved spacing  "));
            db.insert_relationship(&rel).unwrap();
            expected.push((rel.rel_type.to_string(), rel.notes.clone()));
        }
        expected.sort();
        let mut output = Vec::new();
        super::super::export_gedcom(&db, &mut output).unwrap();
        let text = std::str::from_utf8(&output).unwrap();
        assert!(text.contains("1 _KF_REL @"));
        let restored = Database::open_in_memory().unwrap();
        import_gedcom(text, &restored).unwrap();
        assert_eq!(
            restored.list_all_events().unwrap()[0].event_type,
            EventType::Other(label)
        );
        let mut actual: Vec<_> = restored
            .list_all_relationships()
            .unwrap()
            .into_iter()
            .map(|r| (r.rel_type.to_string(), r.notes))
            .collect();
        actual.sort();
        assert_eq!(actual, expected);
    }

    #[test]
    fn literal_at_signs_are_not_confused_with_record_pointers() {
        let db = Database::open_in_memory().unwrap();
        let mut p = Person::new(Sex::Unknown);
        p.notes = Some("@N1@\nContact: person@example.invalid\n@@literal@@".into());
        db.insert_person(&p).unwrap();
        let mut output = Vec::new();
        super::super::export_gedcom(&db, &mut output).unwrap();
        let text = std::str::from_utf8(&output).unwrap();
        assert!(text.contains("1 NOTE @@N1@@"));
        assert!(text.contains("person@@example.invalid"));
        let restored = Database::open_in_memory().unwrap();
        import_gedcom(text, &restored).unwrap();
        assert_eq!(restored.list_people().unwrap()[0].notes, p.notes);
    }

    #[test]
    fn inconsistent_extensions_and_unsupported_fields_do_not_partially_import() {
        for data in [
            "0 HEAD\n0 @I1@ INDI\n1 _KF_REL @I2@\n2 TYPE ParentChild\n0 @I2@ INDI\n0 TRLR\n",
            "0 HEAD\n0 @I1@ INDI\n1 _KF_REL @MISSING@\n2 TYPE Godparent\n0 TRLR\n",
            "0 HEAD\n0 @I1@ INDI\n1 NOTE @N1@\n0 TRLR\n",
            "0 HEAD\n0 @I1@ INDI\n1 BIRT\n2 DATE 1837\n2 DATE 1838\n0 TRLR\n",
            "0 HEAD\n0 @I1@ INDI\n1 BIRT\n2 SOUR @S1@\n3 DATA\n4 DATE 1837\n0 @S1@ SOUR\n1 TITL Archive\n0 TRLR\n",
            "0 HEAD\n0 @I1@ INDI\n1 OBJE @O1@\n0 TRLR\n",
            "0 HEAD\n0 @N1@ NOTE Transcription\n0 TRLR\n",

            "0 HEAD\n0 @I1@ INDI\n1 NAME Test /Person/\n2 GIVN First\n2 GIVN Second\n0 TRLR\n",
            "0 HEAD\n0 @I1@ INDI\n1 NAME Test /Person/\n2 TYPE UnrepresentedType\n0 TRLR\n",
            "0 HEAD\n0 @I1@ INDI\n1 BIRT\n2 SOUR @S1@\n3 PAGE 1\n3 PAGE 2\n0 @S1@ SOUR\n1 TITL Archive\n0 TRLR\n",
            "0 HEAD\n1 CHAR ASCII\n0 @I1@ INDI\n1 NAME J\u{f6}rg /Meyer/\n0 TRLR\n",
            "0 HEAD\n0 @I1@ INDI\n0 @F1@ FAM\n1 HUSB @I1@\n1 NOTE Family evidence\n0 TRLR\n",
        ] {
            let db=Database::open_in_memory().unwrap();
            let existing=Person::new(Sex::Unknown);
            db.insert_person(&existing).unwrap();
            assert!(import_gedcom(data,&db).is_err(),"{data}");
            assert_eq!(db.list_people().unwrap().len(),1);
            assert_eq!(db.list_people().unwrap()[0].id,existing.id);
            assert!(db.list_all_events().unwrap().is_empty());
            assert!(db.list_all_relationships().unwrap().is_empty());
        }
    }

    #[test]
    fn same_name_people_remain_distinct() {
        let db = Database::open_in_memory().unwrap();
        let data = "0 HEAD\n0 @I1@ INDI\n1 NAME John /Smith/\n0 @I2@ INDI\n1 NAME John /Smith/\n0 @F1@ FAM\n1 HUSB @I1@\n1 CHIL @I2@\n0 TRLR\n";
        import_gedcom(data, &db).unwrap();
        assert_eq!(db.list_people().unwrap().len(), 2);
        assert_eq!(db.list_all_relationships().unwrap().len(), 1);
    }

    #[test]
    fn historical_date_expressions_survive_database_and_gedcom_roundtrip() {
        for original in [
            "1837",
            "DEC 1837",
            "ABT 1837",
            "BET 1836 AND 1838",
            "@#DJULIAN@ 10 DEC 1837",
            "FROM 1837 TO 1839",
            "10 FEB 1837/38",
        ] {
            let db = Database::open_in_memory().unwrap();
            let data = format!(
                "0 HEAD\n0 @I1@ INDI\n1 NAME Test /Person/\n1 BIRT\n2 DATE {original}\n0 TRLR\n"
            );
            import_gedcom(&data, &db).unwrap();
            let expected = EventDate::Verbatim(original.to_owned());
            assert_eq!(
                db.list_all_events().unwrap()[0].date.as_ref(),
                Some(&expected)
            );
            let mut output = Vec::new();
            super::super::export_gedcom(&db, &mut output).unwrap();
            let exported = std::str::from_utf8(&output).unwrap();
            assert!(exported
                .lines()
                .any(|line| line == format!("2 DATE {original}")));
            let restored = Database::open_in_memory().unwrap();
            import_gedcom(exported, &restored).unwrap();
            assert_eq!(
                restored.list_all_events().unwrap()[0].date.as_ref(),
                Some(&expected)
            );
        }
    }

    #[test]
    fn event_citations_round_trip_with_notes_and_confidence() {
        let db = Database::open_in_memory().unwrap();
        let data = "0 HEAD\n0 @I1@ INDI\n1 NAME Test /Person/\n1 BIRT\n2 DATE 10 DEC 1837\n2 SOUR @S1@\n3 PAGE folio 150\n3 QUAY 2\n3 _KF_CONFIDENCE Primary\n3 NOTE First line\n4 CONT Second line\n0 @S1@ SOUR\n1 TITL Register\n1 DATE 1837\n1 REPO Archive\n0 TRLR\n";
        import_gedcom(data, &db).unwrap();
        let sources = db.list_sources().unwrap();
        let events = db.list_all_events().unwrap();
        let citations = db.list_citations_for_event(&events[0].id).unwrap();
        assert_eq!(citations.len(), 1);
        assert_eq!(citations[0].source_id, sources[0].id);
        assert_eq!(citations[0].page.as_deref(), Some("folio 150"));
        assert_eq!(citations[0].confidence, ConfidenceLevel::Primary);
        assert_eq!(
            citations[0].notes.as_deref(),
            Some("First line\nSecond line")
        );
        assert_eq!(sources[0].year, Some(1837));
        let mut output = Vec::new();
        super::super::export_gedcom(&db, &mut output).unwrap();
        let restored = Database::open_in_memory().unwrap();
        import_gedcom(std::str::from_utf8(&output).unwrap(), &restored).unwrap();
        let restored_citations = restored.list_all_citations().unwrap();
        assert_eq!(restored_citations.len(), 1);
        assert_eq!(restored_citations[0].confidence, ConfidenceLevel::Primary);
        assert_eq!(restored_citations[0].notes, citations[0].notes);
        assert_eq!(restored_citations[0].page, citations[0].page);
        assert_eq!(
            restored.list_sources().unwrap()[0].repository.as_deref(),
            Some("Archive")
        );
    }

    #[test]
    fn unresolved_citation_and_family_references_are_atomic_errors() {
        for data in [
            "0 HEAD\n0 @I1@ INDI\n1 NAME Test /Person/\n1 BIRT\n2 SOUR @MISSING@\n0 TRLR\n",
            "0 HEAD\n0 @I1@ INDI\n1 NAME Test /Person/\n0 @F1@ FAM\n1 HUSB @I1@\n1 CHIL @MISSING@\n0 TRLR\n",
        ] {
            let db = Database::open_in_memory().unwrap();
            assert!(import_gedcom(data, &db).is_err());
            assert!(db.list_people().unwrap().is_empty());
            assert!(db.list_all_events().unwrap().is_empty());
            assert!(db.list_sources().unwrap().is_empty());
        }
    }

    #[test]
    fn utf8_bom_and_complete_envelope_are_accepted() {
        let db = Database::open_in_memory().unwrap();
        let data = "\u{feff}0 HEAD\r\n1 GEDC\r\n2 VERS 5.5.1\r\n0 @I1@ INDI\r\n1 NAME J\u{f6}rg /M\u{fc}ller/\r\n0 TRLR\r\n";
        import_gedcom(data, &db).unwrap();
        assert_eq!(
            db.list_people().unwrap()[0].display_name(),
            "J\u{f6}rg M\u{fc}ller"
        );
    }

    #[test]
    fn malformed_or_truncated_gedcom_is_rejected_without_inserting_records() {
        for data in [
            "0 HEAD\n0 @I1@ INDI\n1 NAME Test /Person/\n",
            "0 @I1@ INDI\n1 NAME Test /Person/\n0 TRLR\n",
            "0 HEAD\n0 @I1@ INDI\n2 NAME Test /Person/\n0 TRLR\n",
            "0 HEAD\n0 @I1@ INDI\n1 NAME Test /Person/\n0 TRLR\n0 @I2@ INDI\n",
            "0 HEAD\n0 HEAD\n0 TRLR\n",
            "",
        ] {
            let db = Database::open_in_memory().unwrap();
            assert!(import_gedcom(data, &db).is_err(), "accepted {data:?}");
            assert!(db.list_people().unwrap().is_empty());
        }
    }

    #[test]
    fn structured_names_and_multiline_text_round_trip() {
        let data = concat!("0 HEAD\n0 @I1@ INDI\n1 NAME Johann /Meyer/ Jr.\n",
            "2 NPFX Dr.\n2 GIVN Johann  Karl\n2 SURN Meyer\n2 TYPE birth\n",
            "1 NAME Johann /Meier/\n2 TYPE aka\n1 NOTE First  line  \n2 CONT   indented\n2 CONC  tail\n",
            "1 BIRT\n2 PLAC Kork,\n3 CONC  Baden\n2 SOUR @S1@\n3 NOTE Original  text  \n4 CONT   second\n",
            "0 @S1@ SOUR\n1 TITL Church\n2 CONC  register\n1 AUTH Pastor\n2 CONT Second author\n",
            "1 PUBL Printed\n2 CONC  in 1837\n1 REPO Archive\n2 CONT Shelf  1\n0 TRLR\n");
        let db = Database::open_in_memory().unwrap();
        import_gedcom(data, &db).unwrap();
        let person = db.list_people().unwrap().remove(0);
        assert_eq!(person.names[0].given.as_deref(), Some("Johann  Karl"));
        assert_eq!(person.names[0].prefix.as_deref(), Some("Dr."));
        assert_eq!(person.names[0].suffix.as_deref(), Some("Jr."));
        assert_eq!(person.names[1].name_type, NameType::AlsoKnownAs);
        assert_eq!(
            person.notes.as_deref(),
            Some("First  line  \n  indented tail")
        );
        let source = db.list_sources().unwrap().remove(0);
        assert_eq!(source.title, "Church register");
        assert_eq!(source.author.as_deref(), Some("Pastor\nSecond author"));
        assert_eq!(source.publication.as_deref(), Some("Printed in 1837"));
        assert_eq!(source.repository.as_deref(), Some("Archive\nShelf  1"));
        let event = db.list_all_events().unwrap().remove(0);
        assert_eq!(
            db.get_place(event.place_id.as_ref().unwrap()).unwrap().name,
            "Kork, Baden"
        );
        let citation = db.list_all_citations().unwrap().remove(0);
        assert_eq!(
            citation.notes.as_deref(),
            Some("Original  text  \n  second")
        );
        let mut output = Vec::new();
        super::super::export_gedcom(&db, &mut output).unwrap();
        let restored = Database::open_in_memory().unwrap();
        import_gedcom(std::str::from_utf8(&output).unwrap(), &restored).unwrap();
        let restored_person = restored.list_people().unwrap().remove(0);
        assert_eq!(restored_person.names, person.names);
        assert_eq!(restored_person.notes, person.notes);
        let restored_source = restored.list_sources().unwrap().remove(0);
        assert_eq!(restored_source.title, source.title);
        assert_eq!(restored_source.author, source.author);
        assert_eq!(restored_source.publication, source.publication);
        assert_eq!(restored_source.repository, source.repository);
        assert_eq!(
            restored.list_all_citations().unwrap()[0].notes,
            citation.notes
        );
    }

    #[test]
    fn long_utf8_continuations_preserve_text_and_respect_line_limit() {
        let db = Database::open_in_memory().unwrap();
        let original = format!(
            "  {}  \n\n  {}\n",
            "M\u{fc}ller \u{1f600} ".repeat(80),
            "Sch\u{f6}n ".repeat(90)
        );
        let mut person = Person::new(Sex::Unknown);
        person.notes = Some(original.clone());
        db.insert_person(&person).unwrap();
        let mut output = Vec::new();
        super::super::export_gedcom(&db, &mut output).unwrap();
        let text = std::str::from_utf8(&output).unwrap();
        assert!(text.lines().all(|line| line.len() <= 253));
        assert!(text.lines().any(|line| line.starts_with("2 CONC ")));
        assert!(text.contains("2 VERS 5.5.1"));
        let restored = Database::open_in_memory().unwrap();
        import_gedcom(text, &restored).unwrap();
        assert_eq!(
            restored.list_people().unwrap()[0].notes.as_deref(),
            Some(original.as_str())
        );
    }

    #[test]
    fn adopted_and_foster_edges_round_trip_without_false_biological_links() {
        let db = Database::open_in_memory().unwrap();
        let data = concat!("0 HEAD\n0 @I1@ INDI\n1 NAME Birth /Parent/\n1 FAMS @F1@\n",
            "0 @I2@ INDI\n1 NAME Adoptive /Parent/\n1 FAMS @F2@\n",
            "0 @I3@ INDI\n1 NAME Foster /Parent/\n1 FAMS @F3@\n",
            "0 @I4@ INDI\n1 NAME Child /Person/\n1 FAMC @F1@\n2 PEDI birth\n1 FAMC @F2@\n2 PEDI adopted\n1 FAMC @F3@\n2 PEDI foster\n",
            "0 @F1@ FAM\n1 HUSB @I1@\n1 CHIL @I4@\n0 @F2@ FAM\n1 WIFE @I2@\n1 CHIL @I4@\n0 @F3@ FAM\n1 WIFE @I3@\n1 CHIL @I4@\n0 TRLR\n");
        import_gedcom(data, &db).unwrap();
        let check = |database: &Database| {
            let relationships = database.list_all_relationships().unwrap();
            assert_eq!(relationships.len(), 3);
            for (name, kind) in [
                ("Birth Parent", RelationshipType::ParentChild),
                ("Adoptive Parent", RelationshipType::AdoptiveParent),
                ("Foster Parent", RelationshipType::Foster),
            ] {
                assert!(relationships.iter().any(|r| r.rel_type == kind
                    && database.get_person(&r.person1_id).unwrap().display_name() == name
                    && database.get_person(&r.person2_id).unwrap().display_name()
                        == "Child Person"));
            }
        };
        check(&db);
        let mut output = Vec::new();
        super::super::export_gedcom(&db, &mut output).unwrap();
        let output = std::str::from_utf8(&output).unwrap();
        assert_eq!(
            output.lines().filter(|l| l.starts_with("1 FAMS ")).count(),
            3
        );
        assert_eq!(
            output.lines().filter(|l| l.starts_with("1 FAMC ")).count(),
            3
        );
        assert!(output.contains("2 PEDI adopted"));
        assert!(output.contains("2 PEDI foster"));
        let restored = Database::open_in_memory().unwrap();
        import_gedcom(output, &restored).unwrap();
        check(&restored);
    }

    #[test]
    fn unresolved_inconsistent_or_unsupported_pedigree_rolls_back() {
        for data in [
            "0 HEAD\n0 @I1@ INDI\n1 FAMC @MISSING@\n0 TRLR\n",
            "0 HEAD\n0 @I1@ INDI\n1 FAMS @F1@\n0 @F1@ FAM\n1 CHIL @I1@\n0 TRLR\n",
            "0 HEAD\n0 @I1@ INDI\n1 FAMC @F1@\n2 PEDI sealing\n0 @F1@ FAM\n1 CHIL @I1@\n0 TRLR\n",
            "0 HEAD\n0 @I1@ INDI\n1 FAMC @F1@\n2 STAT challenged\n0 @F1@ FAM\n1 CHIL @I1@\n0 TRLR\n",
            "0 HEAD\n0 @I1@ INDI\n1 ADOP\n2 FAMC @F1@\n3 ADOP HUSB\n0 @F1@ FAM\n1 CHIL @I1@\n0 TRLR\n",
            "0 HEAD\n0 @I1@ INDI\n0 @F1@ FAM\n1 CHIL @I1@\n0 @F1@ FAM\n1 CHIL @I1@\n0 TRLR\n",
        ] {
            let db = Database::open_in_memory().unwrap();
            assert!(import_gedcom(data, &db).is_err(), "accepted {data:?}");
            assert!(db.list_people().unwrap().is_empty());
            assert!(db.list_all_relationships().unwrap().is_empty());
        }
    }

    #[test]
    fn joint_family_events_round_trip_with_citations_and_correct_partner() {
        let db = Database::open_in_memory().unwrap();
        let data = concat!("0 HEAD\n0 @I1@ INDI\n1 NAME Johann /Meyer/\n0 @I2@ INDI\n1 NAME Anna /Schmidt/\n",
            "0 @I3@ INDI\n1 NAME Maria /Weber/\n0 @F1@ FAM\n1 HUSB @I1@\n1 WIFE @I2@\n",
            "1 MARR\n2 DATE 10 DEC 1837\n2 PLAC Kork\n2 NOTE Register entry\n2 SOUR @S1@\n3 PAGE 150\n3 NOTE Witnesses\n",
            "1 DIV\n2 DATE 1840\n0 @F2@ FAM\n1 HUSB @I1@\n1 WIFE @I3@\n1 MARR\n2 DATE 1841\n",
            "0 @S1@ SOUR\n1 TITL Marriage register\n0 TRLR\n");
        let stats = import_gedcom(data, &db).unwrap();
        assert_eq!(stats.events, 3);
        let check = |db: &Database| {
            let people = db.list_people().unwrap();
            let find = |name: &str| {
                people
                    .iter()
                    .find(|p| p.display_name() == name)
                    .unwrap()
                    .id
                    .clone()
            };
            let johann = find("Johann Meyer");
            let anna = find("Anna Schmidt");
            let maria = find("Maria Weber");
            assert_eq!(db.list_events_for_person(&johann).unwrap().len(), 3);
            assert_eq!(db.list_events_for_person(&anna).unwrap().len(), 2);
            assert_eq!(db.list_events_for_person(&maria).unwrap().len(), 1);
            let marriage = db
                .list_events_for_person(&anna)
                .unwrap()
                .into_iter()
                .find(|e| e.event_type == EventType::Marriage)
                .unwrap();
            assert!(marriage.partner_id.is_some());
            assert_eq!(
                marriage.date,
                Some(EventDate::Exact(
                    CivilDate::from_ymd_opt(1837, 12, 10).unwrap()
                ))
            );
            assert_eq!(
                db.get_place(marriage.place_id.as_ref().unwrap())
                    .unwrap()
                    .name,
                "Kork"
            );
            assert_eq!(marriage.notes.as_deref(), Some("Register entry"));
            let citations = db.list_citations_for_event(&marriage.id).unwrap();
            assert_eq!(citations.len(), 1);
            assert_eq!(citations[0].page.as_deref(), Some("150"));
            assert_eq!(citations[0].notes.as_deref(), Some("Witnesses"));
            assert!(db.delete_person(&anna).is_err());
            assert!(db.delete_person(&johann).is_err());
            assert_eq!(db.list_all_events().unwrap().len(), 3);
        };
        check(&db);
        let mut gedcom = Vec::new();
        super::super::export_gedcom(&db, &mut gedcom).unwrap();
        let text = std::str::from_utf8(&gedcom).unwrap();
        assert_eq!(text.lines().filter(|l| *l == "1 MARR").count(), 2);
        assert_eq!(text.lines().filter(|l| *l == "1 DIV").count(), 1);
        let restored = Database::open_in_memory().unwrap();
        import_gedcom(text, &restored).unwrap();
        check(&restored);
        let mut archive = Vec::new();
        crate::export_json(&db, &mut archive).unwrap();
        assert!(std::str::from_utf8(&archive).unwrap().contains("1.3.0"));
        let archived = Database::open_in_memory().unwrap();
        crate::import_json(&archived, &mut archive.as_slice()).unwrap();
        check(&archived);
    }

    #[test]
    fn explicit_adoption_preserves_selected_parents_and_one_event() {
        for (selector, expected) in [
            ("HUSB", vec!["Adoptive Father"]),
            ("WIFE", vec!["Adoptive Mother"]),
            ("BOTH", vec!["Adoptive Father", "Adoptive Mother"]),
        ] {
            let data = format!(concat!("0 HEAD\n0 @I1@ INDI\n1 NAME Adoptive /Father/\n1 SEX M\n",
                "0 @I2@ INDI\n1 NAME Adoptive /Mother/\n1 SEX F\n0 @I3@ INDI\n1 NAME Adopted /Child/\n1 FAMC @F1@\n",
                "1 ADOP\n2 DATE 10 DEC 1837\n2 PLAC Kork\n2 NOTE Adoption decree\n2 SOUR @S1@\n3 PAGE 42\n2 FAMC @F1@\n3 ADOP {}\n",
                "0 @F1@ FAM\n1 HUSB @I1@\n1 WIFE @I2@\n1 CHIL @I3@\n0 @S1@ SOUR\n1 TITL Court record\n0 TRLR\n"),selector);
            let db = Database::open_in_memory().unwrap();
            import_gedcom(&data, &db).unwrap();
            let verify = |db: &Database| {
                let people = db.list_people().unwrap();
                let id = |name: &str| {
                    people
                        .iter()
                        .find(|p| p.display_name() == name)
                        .unwrap()
                        .id
                        .clone()
                };
                let child = id("Adopted Child");
                let relationships = db.list_all_relationships().unwrap();
                assert!(!relationships
                    .iter()
                    .any(|r| r.rel_type == RelationshipType::ParentChild));
                let mut parents: Vec<_> = relationships
                    .iter()
                    .filter(|r| {
                        r.rel_type == RelationshipType::AdoptiveParent && r.person2_id == child
                    })
                    .map(|r| db.get_person(&r.person1_id).unwrap().display_name())
                    .collect();
                parents.sort();
                assert_eq!(parents, expected);
                let events = db.list_all_events().unwrap();
                assert_eq!(events.len(), 1);
                let event = &events[0];
                assert_eq!(event.event_type, EventType::Adoption);
                assert_eq!(event.person_id, child);
                assert_eq!(
                    event.date,
                    Some(EventDate::Exact(
                        CivilDate::from_ymd_opt(1837, 12, 10).unwrap()
                    ))
                );
                assert_eq!(event.notes.as_deref(), Some("Adoption decree"));
                assert_eq!(
                    db.get_place(event.place_id.as_ref().unwrap()).unwrap().name,
                    "Kork"
                );
                let citations = db.list_citations_for_event(&event.id).unwrap();
                assert_eq!(citations.len(), 1);
                assert_eq!(citations[0].page.as_deref(), Some("42"));
                assert_eq!(
                    db.get_source(&citations[0].source_id).unwrap().title,
                    "Court record"
                );
                for name in &expected {
                    let parent = id(name);
                    assert_eq!(db.list_events_for_person(&parent).unwrap()[0].id, event.id);
                    assert!(db.delete_person(&parent).is_err());
                }
                assert!(db.delete_person(&child).is_err());
            };
            verify(&db);
            let mut gedcom = Vec::new();
            super::super::export_gedcom(&db, &mut gedcom).unwrap();
            let text = std::str::from_utf8(&gedcom).unwrap();
            assert_eq!(text.lines().filter(|l| *l == "1 ADOP").count(), 1);
            let restored = Database::open_in_memory().unwrap();
            import_gedcom(text, &restored).unwrap();
            verify(&restored);
            let mut archive = Vec::new();
            crate::export_json(&db, &mut archive).unwrap();
            let restored = Database::open_in_memory().unwrap();
            crate::import_json(&restored, &mut archive.as_slice()).unwrap();
            verify(&restored);
        }
    }

    #[test]
    fn version_and_character_encoding_are_checked_in_the_correct_header_scope() {
        for (version, charset) in [("5.5", "ASCII"), ("5.5.1", "UTF-8")] {
            let data=format!("0 HEAD\n1 SOUR OtherApp\n2 VERS 9.8.7\n1 GEDC\n2 VERS {}\n1 CHAR {}\n0 @I1@ INDI\n1 NAME Test /Person/\n0 TRLR\n",version,charset);
            let db = Database::open_in_memory().unwrap();
            import_gedcom(&data, &db).unwrap();
            assert_eq!(db.list_people().unwrap().len(), 1);
        }
        for (version, charset) in [
            ("7.0", "UTF-8"),
            ("5.5.1", "ANSEL"),
            ("5.5.1", "UNICODE"),
            ("4.0", "ASCII"),
        ] {
            let data = format!(
                "0 HEAD\n1 GEDC\n2 VERS {}\n1 CHAR {}\n0 @I1@ INDI\n1 NAME Test /Person/\n0 TRLR\n",
                version, charset
            );
            let db = Database::open_in_memory().unwrap();
            assert!(import_gedcom(&data, &db).is_err());
            assert!(db.list_people().unwrap().is_empty());
        }
    }

    #[test]
    fn adoption_conflicts_and_missing_parent_references_roll_back() {
        for (pedigree, selector) in [
            ("birth", "HUSB"),
            ("foster", "HUSB"),
            ("adopted", "BOTH"),
            ("adopted", "INVALID"),
        ] {
            let data=format!("0 HEAD\n0 @I1@ INDI\n0 @I2@ INDI\n1 FAMC @F1@\n2 PEDI {}\n1 ADOP\n2 FAMC @F1@\n3 ADOP {}\n0 @F1@ FAM\n1 HUSB @I1@\n1 CHIL @I2@\n0 TRLR\n",pedigree,selector);
            let db = Database::open_in_memory().unwrap();
            assert!(import_gedcom(&data, &db).is_err());
            assert!(db.list_people().unwrap().is_empty());
        }
    }

    #[test]
    fn incomplete_joint_event_and_missing_family_citation_are_atomic_errors() {
        for data in [
            "0 HEAD\n0 @I1@ INDI\n0 @F1@ FAM\n1 HUSB @I1@\n1 MARR\n2 DATE 1837\n0 TRLR\n",
            "0 HEAD\n0 @I1@ INDI\n0 @I2@ INDI\n0 @F1@ FAM\n1 HUSB @I1@\n1 WIFE @I2@\n1 MARR\n2 SOUR @MISSING@\n0 TRLR\n",
        ] {
            let db = Database::open_in_memory().unwrap();
            assert!(import_gedcom(data, &db).is_err());
            assert!(db.list_people().unwrap().is_empty());
            assert!(db.list_all_events().unwrap().is_empty());
            assert!(db.list_all_relationships().unwrap().is_empty());
        }
    }

    #[test]
    fn duplicate_xref_rolls_back_import() {
        let db = Database::open_in_memory().unwrap();
        let data =
            "0 HEAD\n0 @I1@ INDI\n1 NAME John /Smith/\n0 @I1@ INDI\n1 NAME Jane /Smith/\n0 TRLR\n";
        assert!(import_gedcom(data, &db).is_err());
        assert!(db.list_people().unwrap().is_empty());
    }
}
