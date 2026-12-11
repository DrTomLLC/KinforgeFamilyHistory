use kinforge_core::{models::*, KinforgeError, KinforgeResult};
use kinforge_storage::Database;
use std::collections::{HashMap, HashSet};
use std::io::Write;

/// Export all data to GEDCOM 5.5 format.
pub fn export_gedcom<W: Write>(db: &Database, writer: &mut W) -> KinforgeResult<()> {
    db.atomic(|| export_gedcom_snapshot(db, writer))
}

fn export_gedcom_snapshot<W: Write>(db: &Database, writer: &mut W) -> KinforgeResult<()> {
    let repositories = db.list_archival_repositories()?;
    let repository_gid: HashMap<_, _> = repositories
        .iter()
        .enumerate()
        .map(|(i, record)| (record.id.clone(), format!("R{}", i + 1)))
        .collect();
    // Validate all repository links before emitting any bytes.
    let sources = db.list_sources()?;
    if sources.iter().any(|source| {
        source
            .repository_ids()
            .any(|id| !repository_gid.contains_key(id))
    }) {
        return Err(KinforgeError::ImportExport(
            "Source repository identity is missing".into(),
        ));
    }
    // Write header
    writeln!(writer, "0 HEAD")?;
    writeln!(writer, "1 SOUR Kinforge")?;
    writeln!(writer, "2 VERS {}", env!("CARGO_PKG_VERSION"))?;
    writeln!(writer, "2 NAME Kinforge Family History")?;
    writeln!(writer, "1 SUBM @SUBMITTER@")?;
    writeln!(writer, "1 GEDC")?;
    writeln!(writer, "2 VERS 5.5.1")?;
    writeln!(writer, "2 FORM LINEAGE-LINKED")?;
    writeln!(writer, "1 CHAR UTF-8")?;

    writeln!(writer, "0 @SUBMITTER@ SUBM")?;
    writeln!(writer, "1 NAME Not specified")?;

    let people = db.list_people()?;
    let all_rels = db.list_all_relationships()?;

    let mut relationship_extensions: HashMap<PersonId, Vec<&Relationship>> = HashMap::new();
    for rel in &all_rels {
        relationship_extensions
            .entry(rel.person1_id.clone())
            .or_default()
            .push(rel);
    }

    // Build short GEDCOM IDs: person UUID → "I<n>"
    let person_gid: HashMap<String, String> = people
        .iter()
        .enumerate()
        .map(|(i, p)| (p.id.as_str(), format!("I{}", i + 1)))
        .collect();
    let source_gid: HashMap<String, String> = sources
        .iter()
        .enumerate()
        .map(|(i, s)| (s.id.as_str(), format!("S{}", i + 1)))
        .collect();

    // Build family records and reciprocal INDI pointers from the same plan.
    let mut family_bytes = Vec::new();
    let joint_events: Vec<_> = db
        .list_all_events()?
        .into_iter()
        .filter(|e| e.partner_id.is_some())
        .collect();
    let mut adoption_links: HashMap<EventId, (usize, &'static str)> = HashMap::new();
    let mut adoptive_family: HashMap<(PersonId, PersonId), (usize, &'static str)> = HashMap::new();
    let mut emitted_joint = HashSet::new();
    let mut family_links: HashMap<PersonId, Vec<(usize, Option<&'static str>)>> = HashMap::new();
    {
        let writer = &mut family_bytes;
        // Export each biological parent-child edge exactly once, even if the
        // parent has a spouse who is not that child's parent.
        let mut fam_counter = 0usize;
        let mut covered: HashSet<(PersonId, PersonId)> = HashSet::new();
        let mut emitted_spouses: HashSet<(String, String)> = HashSet::new();
        for rel in all_rels
            .iter()
            .filter(|r| r.rel_type == RelationshipType::Spouse)
        {
            let mut pair = [rel.person1_id.as_str(), rel.person2_id.as_str()];
            pair.sort();
            if !emitted_spouses.insert((pair[0].clone(), pair[1].clone())) {
                continue;
            }
            let first = db.get_person(&rel.person1_id)?;
            let second = db.get_person(&rel.person2_id)?;
            let (husb, wife) = if first.sex == Sex::Female && second.sex != Sex::Female {
                (&second.id, &first.id)
            } else {
                (&first.id, &second.id)
            };
            fam_counter += 1;
            writeln!(writer, "0 @F{}@ FAM", fam_counter)?;
            // GEDCOM 5.5 has two distinct partner slots. Preserve both references.
            writeln!(writer, "1 HUSB @{}@", gid_for(&person_gid, husb)?)?;
            writeln!(writer, "1 WIFE @{}@", gid_for(&person_gid, wife)?)?;
            family_links
                .entry(husb.clone())
                .or_default()
                .push((fam_counter, None));
            family_links
                .entry(wife.clone())
                .or_default()
                .push((fam_counter, None));
            for event in &joint_events {
                if event.event_type != EventType::Adoption
                    && ((event.person_id == *husb && event.partner_id.as_ref() == Some(wife))
                        || (event.person_id == *wife && event.partner_id.as_ref() == Some(husb)))
                {
                    write_event(writer, db, &source_gid, event)?;
                    emitted_joint.insert(event.id.clone());
                }
            }
            // A two-parent adoption is one event with two explicit parent edges.
            let mut adopted_children = HashSet::new();
            for event in joint_events
                .iter()
                .filter(|e| e.event_type == EventType::Adoption && e.additional_parent_id.is_some())
            {
                let matches_pair = (event.partner_id.as_ref() == Some(husb)
                    && event.additional_parent_id.as_ref() == Some(wife))
                    || (event.partner_id.as_ref() == Some(wife)
                        && event.additional_parent_id.as_ref() == Some(husb));
                if !matches_pair {
                    continue;
                }
                for parent in [husb, wife] {
                    if !all_rels.iter().any(|r| {
                        r.rel_type == RelationshipType::AdoptiveParent
                            && r.person1_id == *parent
                            && r.person2_id == event.person_id
                    }) {
                        return Err(KinforgeError::ImportExport(
                            "Adoption event is missing an explicit adoptive relationship".into(),
                        ));
                    }
                    if adoptive_family
                        .get(&(parent.clone(), event.person_id.clone()))
                        .is_some_and(|(family, _)| *family != fam_counter)
                    {
                        return Err(KinforgeError::ImportExport(
                            "Overlapping adoptive families cannot be represented unambiguously"
                                .into(),
                        ));
                    }
                }
                if adopted_children.insert(event.person_id.clone()) {
                    writeln!(
                        writer,
                        "1 CHIL @{}@",
                        gid_for(&person_gid, &event.person_id)?
                    )?;
                    family_links
                        .entry(event.person_id.clone())
                        .or_default()
                        .push((fam_counter, Some("adopted")));
                    adoptive_family.insert(
                        (husb.clone(), event.person_id.clone()),
                        (fam_counter, "HUSB"),
                    );
                    adoptive_family.insert(
                        (wife.clone(), event.person_id.clone()),
                        (fam_counter, "WIFE"),
                    );
                }
                adoption_links.insert(event.id.clone(), (fam_counter, "BOTH"));
            }
            let mut children = HashSet::new();
            for child in all_rels.iter().filter(|r| {
                r.rel_type == RelationshipType::ParentChild && r.person1_id == rel.person1_id
            }) {
                if !adopted_children.contains(&child.person2_id)
                    && all_rels.iter().any(|r| {
                        r.rel_type == RelationshipType::ParentChild
                            && r.person1_id == rel.person2_id
                            && r.person2_id == child.person2_id
                    })
                    && !covered.contains(&(rel.person1_id.clone(), child.person2_id.clone()))
                    && !covered.contains(&(rel.person2_id.clone(), child.person2_id.clone()))
                    && children.insert(child.person2_id.clone())
                {
                    writeln!(
                        writer,
                        "1 CHIL @{}@",
                        gid_for(&person_gid, &child.person2_id)?
                    )?;
                    family_links
                        .entry(child.person2_id.clone())
                        .or_default()
                        .push((fam_counter, Some("birth")));
                    covered.insert((rel.person1_id.clone(), child.person2_id.clone()));
                    covered.insert((rel.person2_id.clone(), child.person2_id.clone()));
                }
            }
        }

        for rel in all_rels
            .iter()
            .filter(|r| r.rel_type == RelationshipType::ParentChild)
        {
            if covered.insert((rel.person1_id.clone(), rel.person2_id.clone())) {
                fam_counter += 1;
                writeln!(writer, "0 @F{}@ FAM", fam_counter)?;
                let parent = db.get_person(&rel.person1_id)?;
                let slot = if parent.sex == Sex::Female {
                    "WIFE"
                } else {
                    "HUSB"
                };
                writeln!(
                    writer,
                    "1 {} @{}@",
                    slot,
                    gid_for(&person_gid, &rel.person1_id)?
                )?;
                writeln!(
                    writer,
                    "1 CHIL @{}@",
                    gid_for(&person_gid, &rel.person2_id)?
                )?;
                family_links
                    .entry(rel.person1_id.clone())
                    .or_default()
                    .push((fam_counter, None));
                family_links
                    .entry(rel.person2_id.clone())
                    .or_default()
                    .push((fam_counter, Some("birth")));
            }
        }

        // Non-biological edges get their own family record to avoid inventing a
        // partnership or assigning adoption to another, unrecorded parent.
        let mut covered_nonbiological = HashSet::new();
        for rel in all_rels.iter().filter(|r| {
            matches!(
                r.rel_type,
                RelationshipType::AdoptiveParent | RelationshipType::Foster
            )
        }) {
            let pedigree = if rel.rel_type == RelationshipType::AdoptiveParent {
                "adopted"
            } else {
                "foster"
            };
            if !covered_nonbiological.insert((
                rel.person1_id.clone(),
                rel.person2_id.clone(),
                pedigree,
            )) {
                continue;
            }
            if rel.rel_type == RelationshipType::AdoptiveParent
                && adoptive_family.contains_key(&(rel.person1_id.clone(), rel.person2_id.clone()))
            {
                continue;
            }
            fam_counter += 1;
            writeln!(writer, "0 @F{}@ FAM", fam_counter)?;
            let parent = db.get_person(&rel.person1_id)?;
            let slot = if parent.sex == Sex::Female {
                "WIFE"
            } else {
                "HUSB"
            };
            writeln!(
                writer,
                "1 {} @{}@",
                slot,
                gid_for(&person_gid, &rel.person1_id)?
            )?;
            writeln!(
                writer,
                "1 CHIL @{}@",
                gid_for(&person_gid, &rel.person2_id)?
            )?;
            family_links
                .entry(rel.person1_id.clone())
                .or_default()
                .push((fam_counter, None));
            family_links
                .entry(rel.person2_id.clone())
                .or_default()
                .push((fam_counter, Some(pedigree)));
            if rel.rel_type == RelationshipType::AdoptiveParent {
                adoptive_family.insert(
                    (rel.person1_id.clone(), rel.person2_id.clone()),
                    (fam_counter, slot),
                );
            }
        }
    }

    for event in joint_events
        .iter()
        .filter(|e| e.event_type == EventType::Adoption && e.additional_parent_id.is_none())
    {
        let parent = event.partner_id.as_ref().unwrap();
        let link = adoptive_family
            .get(&(parent.clone(), event.person_id.clone()))
            .ok_or_else(|| {
                KinforgeError::ImportExport(
                    "Adoption event has no matching adoptive relationship".into(),
                )
            })?;
        adoption_links.insert(event.id.clone(), *link);
    }

    // ── INDI records ──────────────────────────────────────────────────────────
    for person in &people {
        let gid = person_gid.get(&person.id.as_str()).unwrap();
        writeln!(writer, "0 @{}@ INDI", gid)?;

        for name in &person.names {
            let given = name.given.as_deref().unwrap_or("");
            let surname = name.surname.as_deref().unwrap_or("");
            write_text(writer, 1, "NAME", &format!("{}/{}/", given, surname))?;
            if let Some(ref value) = name.given {
                write_text(writer, 2, "GIVN", value)?;
            }
            if let Some(ref value) = name.surname {
                write_text(writer, 2, "SURN", value)?;
            }
            if let Some(ref pfx) = name.prefix {
                write_text(writer, 2, "NPFX", pfx)?;
            }
            if let Some(ref sfx) = name.suffix {
                write_text(writer, 2, "NSFX", sfx)?;
            }
            let name_type = match name.name_type {
                NameType::Birth => "birth",
                NameType::Married => "married",
                NameType::AlsoKnownAs => "aka",
                NameType::Nickname => "nickname",
                NameType::Other => "other",
            };
            writeln!(writer, "2 TYPE {}", name_type)?;
        }

        let sex_code = match person.sex {
            Sex::Male => "M",
            Sex::Female => "F",
            Sex::Unknown => "U",
        };
        writeln!(writer, "1 SEX {}", sex_code)?;

        let events = db.list_events_for_person(&person.id)?;
        for event in &events {
            if event.partner_id.is_none() {
                write_event(writer, db, &source_gid, event)?;
            } else if event.event_type == EventType::Adoption && event.person_id == person.id {
                let (family, role) = adoption_links.get(&event.id).ok_or_else(|| {
                    KinforgeError::ImportExport("Adoption lacks a matching family".into())
                })?;
                write_event(writer, db, &source_gid, event)?;
                writeln!(writer, "2 FAMC @F{}@", family)?;
                writeln!(writer, "3 ADOP {}", role)?;
            }
        }

        if let Some(ref notes) = person.notes {
            write_text(writer, 1, "NOTE", notes)?;
        }
        if let Some(relationships) = relationship_extensions.get(&person.id) {
            for rel in relationships {
                writeln!(
                    writer,
                    "1 _KF_REL @{}@",
                    gid_for(&person_gid, &rel.person2_id)?
                )?;
                writeln!(writer, "2 TYPE {}", rel.rel_type)?;
                if let Some(notes) = &rel.notes {
                    write_text(writer, 2, "NOTE", notes)?;
                }
            }
        }
        if let Some(links) = family_links.get(&person.id) {
            for (family, pedigree) in links {
                if let Some(pedigree) = pedigree {
                    writeln!(writer, "1 FAMC @F{}@", family)?;
                    writeln!(writer, "2 PEDI {}", pedigree)?;
                } else {
                    writeln!(writer, "1 FAMS @F{}@", family)?;
                }
            }
        }
    }

    // ── SOUR records ──────────────────────────────────────────────────────────
    if emitted_joint.len() + adoption_links.len() != joint_events.len() {
        return Err(KinforgeError::ImportExport(
            "Joint event has no matching spouse relationship; refusing to omit or invent family"
                .into(),
        ));
    }
    writer.write_all(&family_bytes)?;
    for source in &sources {
        let gid = source_gid.get(&source.id.as_str()).unwrap();
        writeln!(writer, "0 @{}@ SOUR", gid)?;
        write_text(writer, 1, "TITL", &source.title)?;
        if let Some(ref auth) = source.author {
            write_text(writer, 1, "AUTH", auth)?;
        }
        if let Some(ref publ) = source.publication {
            write_text(writer, 1, "PUBL", publ)?;
        }
        if let Some(year) = source.year {
            writeln!(writer, "1 _KF_YEAR {}", year)?;
        }
        if !source.repository_holdings.is_empty() {
            for (position, holding) in source.repository_holdings.iter().enumerate() {
                writeln!(
                    writer,
                    "1 REPO @{}@",
                    repository_gid[&holding.repository_id]
                )?;
                writeln!(writer, "2 _KF_HOLDING Y")?;
                if position == 0 {
                    if let Some(text) = &source.repository {
                        write_text(writer, 2, "_KF_SOURCE_TEXT", text)?;
                    }
                }
                for call in &holding.call_numbers {
                    write_text(writer, 2, "CALN", &call.number)?;
                    // GEDCOM 5.5.1 permits at most one MEDI enumeration per
                    // CALN. Preserve remaining and nonstandard classifications
                    // using a private sibling tag in original order.
                    for (index, media) in call.media_types.iter().enumerate() {
                        let standard = super::standard_holding_media(index, media);
                        write_text(
                            writer,
                            3,
                            if standard { "MEDI" } else { "_KF_MEDIA" },
                            media,
                        )?;
                    }
                }
                if let Some(note) = &holding.notes {
                    write_text(writer, 2, "NOTE", note)?;
                }
            }
        } else if let Some(id) = &source.repository_id {
            writeln!(writer, "1 REPO @{}@", repository_gid[id])?;
            // A private marker distinguishes absent verbatim text from the
            // fallback transcript of a standard incoming repository citation.
            writeln!(writer, "2 _KF_VERBATIM Y")?;
            if let Some(text) = &source.repository {
                write_text(writer, 2, "NOTE", text)?;
            }
        } else if let Some(ref repository) = source.repository {
            writeln!(writer, "1 REPO")?;
            write_text(writer, 2, "NOTE", repository)?;
        }
        if let Some(ref notes) = source.notes {
            write_text(writer, 1, "NOTE", notes)?;
        }
    }

    for record in &repositories {
        writeln!(writer, "0 @{}@ REPO", repository_gid[&record.id])?;
        write_text(writer, 1, "NAME", &record.name)?;
        if [
            &record.street_address,
            &record.locality,
            &record.region,
            &record.postal_code,
            &record.country,
        ]
        .iter()
        .any(|s| !s.is_empty())
        {
            write_text(writer, 1, "ADDR", &record.street_address)?;
            for (tag, value) in [
                ("CITY", &record.locality),
                ("STAE", &record.region),
                ("POST", &record.postal_code),
                ("CTRY", &record.country),
            ] {
                if !value.is_empty() {
                    write_text(writer, 2, tag, value)?;
                }
            }
        }
        for (tag, value) in [
            ("PHON", &record.telephone),
            ("EMAIL", &record.email),
            ("WWW", &record.website),
        ] {
            if !value.is_empty() {
                write_text(writer, 1, tag, value)?;
            }
        }
        write_text(writer, 1, "_KF_PROVENANCE", &record.provenance)?;
    }
    writeln!(writer, "0 TRLR")?;
    writer.flush()?;
    Ok(())
}

fn write_event<W: Write>(
    writer: &mut W,
    db: &Database,
    source_gid: &HashMap<String, String>,
    event: &Event,
) -> KinforgeResult<()> {
    let tag = event_type_to_gedcom_tag(&event.event_type);
    if let Some(description) = &event.description {
        write_text(writer, 1, tag, description)?;
    } else {
        writeln!(writer, "1 {}", tag)?;
    }
    if let EventType::Other(label) = &event.event_type {
        if label.trim().is_empty() {
            return Err(KinforgeError::ImportExport(
                "Empty custom event classification".into(),
            ));
        }
        write_text(writer, 2, "TYPE", label)?;
    }

    if let Some(ref date) = event.date {
        let expression = gedcom_date_str(date);
        if expression.len() > 246 {
            return Err(KinforgeError::ImportExport(
                "Date expression exceeds GEDCOM line length; use native archive to preserve it"
                    .into(),
            ));
        }
        if expression.contains(['\r', '\n']) {
            return Err(KinforgeError::ImportExport(
                "Date expression contains a line break".into(),
            ));
        }
        writeln!(writer, "2 DATE {}", expression)?;
    }
    if let Some(ref place_id) = event.place_id {
        let place = db.get_place(place_id)?;
        write_text(writer, 2, "PLAC", &place.name)?;
    }
    if let Some(ref notes) = event.notes {
        write_text(writer, 2, "NOTE", notes)?;
    }

    // Inline citations for this event
    let citations = db.list_citations_for_event(&event.id)?;
    for cit in &citations {
        let sgid = source_gid.get(&cit.source_id.as_str()).ok_or_else(|| {
            KinforgeError::ImportExport(format!("Missing citation source {}", cit.source_id))
        })?;
        writeln!(writer, "2 SOUR @{}@", sgid)?;
        if let Some(ref page) = cit.page {
            write_text(writer, 3, "PAGE", page)?;
        }
        writeln!(writer, "3 QUAY {}", confidence_to_quay(&cit.confidence))?;
        writeln!(writer, "3 _KF_CONFIDENCE {}", cit.confidence)?;
        if let Some(ref notes) = cit.notes {
            write_text(writer, 3, "NOTE", notes)?;
        }
    }
    Ok(())
}

fn gid_for<'a>(map: &'a HashMap<String, String>, id: &PersonId) -> KinforgeResult<&'a str> {
    map.get(&id.as_str())
        .map(String::as_str)
        .ok_or_else(|| KinforgeError::ImportExport(format!("Missing family person {}", id)))
}

fn write_text<W: Write>(writer: &mut W, level: u8, tag: &str, value: &str) -> KinforgeResult<()> {
    let normalized = value
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .replace('@', "@@");
    for (index, line) in normalized.split('\n').enumerate() {
        let first = if index == 0 {
            format!("{level} {tag} ")
        } else {
            format!("{} CONT ", level + 1)
        };
        let continuation = format!("{} CONC ", level + 1);
        let mut remaining = line;
        let mut prefix = first.as_str();
        loop {
            // 255 bytes including a possible CRLF; never split a UTF-8 codepoint.
            let mut end = remaining.len().min(253 - prefix.len());
            while !remaining.is_char_boundary(end) {
                end -= 1;
            }
            writeln!(writer, "{}{}", prefix, &remaining[..end])?;
            remaining = &remaining[end..];
            if remaining.is_empty() {
                break;
            }
            prefix = &continuation;
        }
    }
    Ok(())
}

fn event_type_to_gedcom_tag(et: &EventType) -> &'static str {
    match et {
        EventType::Birth => "BIRT",
        EventType::Death => "DEAT",
        EventType::Marriage => "MARR",
        EventType::Divorce => "DIV",
        EventType::DivorceFiled => "DIVF",
        EventType::Adoption => "ADOP",
        EventType::Burial => "BURI",
        EventType::Baptism => "BAPM",
        EventType::Christening => "CHR",
        EventType::AdultChristening => "CHRA",
        EventType::Residence => "RESI",
        EventType::Occupation => "OCCU",
        EventType::Education => "EDUC",
        EventType::Military => "MILI",
        EventType::Naturalization => "NATU",
        EventType::Census => "CENS",
        EventType::Emigration => "EMIG",
        EventType::Immigration => "IMMI",
        EventType::Other(_) => "EVEN",
    }
}

fn gedcom_date_str(date: &EventDate) -> String {
    let fmt = |d: &kinforge_core::calendar::CivilDate| d.short().to_uppercase();
    match date {
        EventDate::Exact(d) => fmt(d),
        EventDate::Approximate(d) => format!("ABT {}", fmt(d)),
        EventDate::Before(d) => format!("BEF {}", fmt(d)),
        EventDate::After(d) => format!("AFT {}", fmt(d)),
        EventDate::Between(d1, d2) => format!("BET {} AND {}", fmt(d1), fmt(d2)),
        EventDate::Verbatim(value) => value.clone(),
        EventDate::Unknown => "UNKNOWN".to_string(),
    }
}

fn confidence_to_quay(c: &ConfidenceLevel) -> u8 {
    match c {
        ConfidenceLevel::Unreliable => 0,
        ConfidenceLevel::Questionable => 1,
        ConfidenceLevel::Secondary => 2,
        ConfidenceLevel::Primary => 2,
        ConfidenceLevel::Direct => 3,
    }
}

#[cfg(test)]
mod write_failure_tests {
    use super::*;
    use std::io::{self, Write};

    struct FailingWriter {
        remaining: usize,
        fail_flush: bool,
    }

    impl Write for FailingWriter {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            if self.remaining == 0 {
                return Err(io::Error::other("simulated write failure"));
            }
            let n = self.remaining.min(buf.len());
            self.remaining -= n;
            Ok(n)
        }

        fn flush(&mut self) -> io::Result<()> {
            if self.fail_flush {
                Err(io::Error::other("simulated flush failure"))
            } else {
                Ok(())
            }
        }
    }

    #[test]
    fn gedcom_propagates_initial_and_partial_write_failures() {
        let db = Database::open_in_memory().unwrap();
        for remaining in [0, 12, 65] {
            let mut writer = FailingWriter {
                remaining,
                fail_flush: false,
            };
            assert!(export_gedcom(&db, &mut writer).is_err());
        }
    }

    #[test]
    fn blended_family_preserves_parent_edges() {
        let db = Database::open_in_memory().unwrap();
        let a = Person::new(Sex::Male);
        let b = Person::new(Sex::Female);
        let shared = Person::new(Sex::Unknown);
        let prior = Person::new(Sex::Unknown);
        for person in [&a, &b, &shared, &prior] {
            db.insert_person(person).unwrap();
        }
        for (kind, left, right) in [
            (RelationshipType::Spouse, &a.id, &b.id),
            (RelationshipType::ParentChild, &a.id, &shared.id),
            (RelationshipType::ParentChild, &b.id, &shared.id),
            (RelationshipType::ParentChild, &a.id, &prior.id),
        ] {
            db.insert_relationship(&Relationship::new(kind, left.clone(), right.clone()))
                .unwrap();
        }
        let mut output = Vec::new();
        export_gedcom(&db, &mut output).unwrap();
        let restored = Database::open_in_memory().unwrap();
        super::super::import_gedcom(std::str::from_utf8(&output).unwrap(), &restored).unwrap();
        let relationships = restored.list_all_relationships().unwrap();
        assert_eq!(
            relationships
                .iter()
                .filter(|r| r.rel_type == RelationshipType::ParentChild)
                .count(),
            3
        );
        assert_eq!(
            relationships
                .iter()
                .filter(|r| r.rel_type == RelationshipType::Spouse)
                .count(),
            1
        );
        let children: HashSet<_> = relationships
            .iter()
            .filter(|r| r.rel_type == RelationshipType::ParentChild)
            .map(|r| r.person2_id.clone())
            .collect();
        assert_eq!(children.len(), 2);
    }

    #[test]
    fn direct_gedcom_export_preserves_snapshot_during_concurrent_event_deletion() {
        let dir = std::env::temp_dir().join(format!("kf-export-snapshot-{}", PersonId::new()));
        std::fs::create_dir(&dir).unwrap();
        struct Cleanup(std::path::PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let _cleanup = Cleanup(dir.clone());
        let path = dir.join("synthetic.db");
        let db = Database::open(&path).unwrap();
        let person = Person::new(Sex::Unknown);
        db.insert_person(&person).unwrap();
        let event = Event::new(EventType::Birth, person.id.clone());
        db.insert_event(&event).unwrap();
        let concurrent = Database::open(&path).unwrap();

        struct ConcurrentWriter<'a> {
            bytes: Vec<u8>,
            concurrent: &'a Database,
            event: &'a EventId,
            deleted: bool,
        }
        impl Write for ConcurrentWriter<'_> {
            fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
                self.bytes.extend_from_slice(buf);
                if !self.deleted && self.bytes.ends_with(b" INDI\n") {
                    self.concurrent
                        .delete_event(self.event)
                        .map_err(|err| io::Error::other(err.to_string()))?;
                    self.deleted = true;
                }
                Ok(buf.len())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }

        let mut writer = ConcurrentWriter {
            bytes: Vec::new(),
            concurrent: &concurrent,
            event: &event.id,
            deleted: false,
        };
        export_gedcom(&db, &mut writer).unwrap();
        assert!(writer.deleted);
        assert!(concurrent.get_event(&event.id).is_err());
        let restored = Database::open_in_memory().unwrap();
        super::super::import_gedcom(std::str::from_utf8(&writer.bytes).unwrap(), &restored)
            .unwrap();
        let events = restored.list_all_events().unwrap();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].event_type, EventType::Birth);
        assert!(db.get_event(&event.id).is_err());
    }

    #[test]
    fn gedcom_propagates_flush_failure() {
        let db = Database::open_in_memory().unwrap();
        let mut writer = FailingWriter {
            remaining: usize::MAX,
            fail_flush: true,
        };
        assert!(export_gedcom(&db, &mut writer).is_err());
    }
}
