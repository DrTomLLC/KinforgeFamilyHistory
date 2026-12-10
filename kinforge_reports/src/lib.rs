pub mod family_integrity;

use colored::Colorize;
use kinforge_core::calendar::CivilDate;
use kinforge_core::{models::*, KinforgeResult};
use kinforge_storage::Database;

// ─── helpers ────────────────────────────────────────────────────────────────

fn fmt_id(id: &str) -> String {
    id.bright_black().to_string()
}

fn fmt_sex(sex: &Sex) -> String {
    match sex {
        Sex::Male => "male".bright_blue().to_string(),
        Sex::Female => "female".bright_magenta().to_string(),
        Sex::Unknown => "unknown".bright_black().to_string(),
    }
}

fn year_from_date(date: &EventDate) -> Option<String> {
    match date {
        EventDate::Exact(nd)
        | EventDate::Approximate(nd)
        | EventDate::Before(nd)
        | EventDate::After(nd) => Some(nd.year_string()),
        EventDate::Between(nd, _) => Some(nd.year_string()),
        EventDate::Unknown | EventDate::Verbatim(_) => None,
    }
}

// ─── individual report ──────────────────────────────────────────────────────

/// Generate a colored individual summary report.
pub fn individual_report(db: &Database, person_id: &PersonId) -> KinforgeResult<String> {
    let person = db.get_person(person_id)?;
    let events = db.list_events_for_person(person_id)?;
    let relationships = db.list_relationships_for_person(person_id)?;

    let mut out = String::new();

    // Header bar
    let header = format!("  {}  ", person.display_name());
    out.push_str(&format!("{}\n", header.bold().bright_cyan().on_black()));
    out.push_str(&format!("{}\n", "─".repeat(header.len()).bright_black()));

    // Core fields
    out.push_str(&format!(
        "{} {}\n",
        "ID: ".cyan(),
        fmt_id(&person.id.to_string())
    ));
    out.push_str(&format!("{} {}\n", "Sex:".cyan(), fmt_sex(&person.sex)));

    // Life span
    let birth = events
        .iter()
        .find(|e| matches!(e.event_type, EventType::Birth));
    let death = events
        .iter()
        .find(|e| matches!(e.event_type, EventType::Death));
    let born_str = birth
        .and_then(|e| e.date.as_ref())
        .map(|d| d.to_string())
        .unwrap_or_else(|| "?".to_string());
    let died_str = death
        .and_then(|e| e.date.as_ref())
        .map(|d| d.to_string())
        .unwrap_or_else(|| "living".to_string());
    out.push_str(&format!(
        "{} {} \u{2013} {}\n",
        "Life:".cyan(),
        born_str.yellow(),
        died_str.yellow()
    ));

    // All names with indexes (so user knows which index to use for update-name / delete-name)
    if !person.names.is_empty() {
        out.push_str(&format!("\n{}\n", "Names:".cyan().bold()));
        for (i, name) in person.names.iter().enumerate() {
            out.push_str(&format!(
                "  {} {} {}\n",
                format!("[{}]", i).yellow(),
                name.full_name().bold(),
                format!("({})", name.name_type).bright_black()
            ));
        }
    }

    // Notes
    if let Some(ref notes) = person.notes {
        out.push_str(&format!("\n{} {}\n", "Notes:".cyan(), notes));
    }

    // Events
    if !events.is_empty() {
        out.push_str(&format!("\n{}\n", "Events:".cyan().bold()));
        for event in &events {
            out.push_str(&format!("  {}", event.event_type.to_string().bright_cyan()));
            if let Some(ref date) = event.date {
                out.push_str(&format!(": {}", date.to_string().yellow()));
            }
            if let Some(ref place_id) = event.place_id {
                if let Ok(place) = db.get_place(place_id) {
                    out.push_str(&format!(" at {}", place.name.green()));
                }
            }
            if let Some(ref notes) = event.notes {
                out.push_str(&format!(" {}", format!("[{}]", notes).bright_black()));
            }
            out.push('\n');
        }
    }

    // Relationships
    if !relationships.is_empty() {
        out.push_str(&format!("\n{}\n", "Relationships:".cyan().bold()));
        for rel in &relationships {
            let other_id = if rel.person1_id == *person_id {
                &rel.person2_id
            } else {
                &rel.person1_id
            };
            if let Ok(other) = db.get_person(other_id) {
                let role = describe_relationship(&rel.rel_type, person_id, &rel.person1_id);
                out.push_str(&format!(
                    "  {} {} {}\n",
                    role.cyan(),
                    other.display_name().bold(),
                    fmt_id(&other.id.to_string())
                ));
            }
        }
    }

    // Research Tasks linked to this person
    let tasks = db.list_tasks_for_person(person_id).unwrap_or_default();
    if !tasks.is_empty() {
        out.push_str(&format!("\n{}\n", "Research Tasks:".cyan().bold()));
        for task in &tasks {
            let status_marker = match task.status {
                TaskStatus::Pending => "[ ]".bright_black(),
                TaskStatus::InProgress => "[~]".yellow(),
                TaskStatus::Done => "[✓]".green(),
            };
            out.push_str(&format!(
                "  {} {}\n",
                status_marker,
                task.description.bold()
            ));
        }
    }

    out.push('\n');
    Ok(out)
}

fn describe_relationship(
    rel_type: &RelationshipType,
    subject: &PersonId,
    person1: &PersonId,
) -> &'static str {
    match rel_type {
        RelationshipType::Spouse => "Spouse:      ",
        RelationshipType::Sibling => "Sibling:     ",
        RelationshipType::HalfSibling => "Half-sibling:",
        RelationshipType::ParentChild => {
            if subject == person1 {
                "Parent of:   "
            } else {
                "Child of:    "
            }
        }
        RelationshipType::AdoptiveParent => {
            if subject == person1 {
                "Adopted:     "
            } else {
                "Adoptive par:"
            }
        }
        RelationshipType::Godparent => {
            if subject == person1 {
                "Godparent of:"
            } else {
                "Godchild of: "
            }
        }
        RelationshipType::StepParent => {
            if subject == person1 {
                "Step-parent: "
            } else {
                "Step-child:  "
            }
        }
        RelationshipType::Foster => {
            if subject == person1 {
                "Fostered:    "
            } else {
                "Foster par:  "
            }
        }
    }
}

// ─── people list report ─────────────────────────────────────────────────────

/// Generate a colored list of all people, showing birth year where known.
pub fn people_list_report(db: &Database) -> KinforgeResult<String> {
    let people = db.list_people()?;
    let mut out = String::new();

    out.push_str(&format!(
        "{}\n\n",
        format!("  {} people in database  ", people.len())
            .bold()
            .bright_cyan()
            .on_black()
    ));

    for person in &people {
        let birth_year = db
            .list_events_for_person(&person.id)
            .ok()
            .and_then(|evts| {
                evts.into_iter()
                    .find(|e| matches!(e.event_type, EventType::Birth))
                    .and_then(|e| e.date)
                    .and_then(|d| year_from_date(&d))
            })
            .map(|y| format!(" b.{}", y))
            .unwrap_or_default();

        out.push_str(&format!(
            "  {} {} {}{}\n",
            fmt_id(&person.id.to_string()),
            person.display_name().bold(),
            format!("({})", person.sex).bright_black(),
            birth_year.yellow()
        ));
    }
    Ok(out)
}

// ─── ancestor report ────────────────────────────────────────────────────────

/// Generate an ancestor report using the conventional Ahnentafel slots
/// only for unambiguous recorded biological parents. Missing or competing
/// parents never cause another individual to shift into the wrong slot.
pub fn ancestor_report(
    db: &Database,
    person_id: &PersonId,
    generations: u32,
) -> KinforgeResult<String> {
    let mut out = String::new();
    out.push_str(&format!(
        "{}\n\n",
        "  Ancestor Report (Ahnentafel)  "
            .bold()
            .bright_cyan()
            .on_black()
    ));
    out.push_str("Numbers follow recorded biological links and recorded sex; they are not proof of parentage.\n");
    out.push_str("Unnumbered branches contain unresolved or non-unique numbering slots.\n\n");
    append_lineage(db, person_id, generations, true, &mut out)?;
    Ok(out)
}

/// Generate a descendant report of recorded biological children.
pub fn descendant_report(
    db: &Database,
    person_id: &PersonId,
    generations: u32,
) -> KinforgeResult<String> {
    let mut out = String::new();
    out.push_str(&format!(
        "{}\n\n",
        "  Descendant Report  ".bold().bright_cyan().on_black()
    ));
    out.push_str(
        "Recorded biological links only; other family roles appear in the family group sheet.\n\n",
    );
    append_lineage(db, person_id, generations, false, &mut out)?;
    Ok(out)
}

/// Exact decimal multiplication avoids overflowing a fixed-width Ahnentafel
/// counter on a deep, sparse pedigree.
fn next_ahnentafel(number: &str, maternal: bool) -> String {
    let mut carry = u8::from(maternal);
    let mut digits = Vec::with_capacity(number.len() + 1);
    for digit in number.bytes().rev() {
        let value = (digit - b'0') * 2 + carry;
        digits.push(b'0' + value % 10);
        carry = value / 10;
    }
    if carry != 0 {
        digits.push(b'0' + carry);
    }
    digits.reverse();
    digits.into_iter().map(char::from).collect()
}

/// Deduplicate presentation by exact identity without deleting the underlying
/// relationship records or their evidence. Never conflate matching names.
fn ordered_people(db: &Database, mut ids: Vec<PersonId>) -> KinforgeResult<Vec<Person>> {
    ids.sort_by_key(PersonId::as_str);
    ids.dedup();
    let mut people = ids
        .iter()
        .map(|id| db.get_person(id))
        .collect::<KinforgeResult<Vec<_>>>()?;
    people.sort_by_cached_key(|person| (person.display_name().to_lowercase(), person.id.as_str()));
    Ok(people)
}

enum LineageVisit {
    Enter {
        id: PersonId,
        depth: u32,
        number: Option<String>,
    },
    Leave(PersonId),
}

fn append_lineage(
    db: &Database,
    person_id: &PersonId,
    max_depth: u32,
    ancestors: bool,
    out: &mut String,
) -> KinforgeResult<()> {
    append_lineage_with(db, person_id, max_depth, ancestors, out, |id| {
        db.list_relationships_for_person(id)
    })
}

fn append_lineage_with(
    db: &Database,
    person_id: &PersonId,
    max_depth: u32,
    ancestors: bool,
    out: &mut String,
    relationships: impl Fn(&PersonId) -> KinforgeResult<Vec<Relationship>>,
) -> KinforgeResult<()> {
    use std::collections::HashSet;
    let mut active_path = HashSet::new();
    let mut visits = vec![LineageVisit::Enter {
        id: person_id.clone(),
        depth: 0,
        number: ancestors.then(|| "1".into()),
    }];
    // Iterative traversal avoids process-stack overflow. An active-path
    // guard stops malformed cycles but still permits pedigree collapse:
    // the same ancestor can appear on two distinct legitimate paths.
    while let Some(visit) = visits.pop() {
        let (id, depth, number) = match visit {
            LineageVisit::Leave(id) => {
                active_path.remove(&id);
                continue;
            }
            LineageVisit::Enter { id, depth, number } => (id, depth, number),
        };
        let person = db.get_person(&id)?;
        let indent = "  ".repeat(depth as usize);
        if !active_path.insert(id.clone()) {
            out.push_str(&format!(
                "{indent}[Cycle: branch stopped] {} ({})\n",
                person.display_name(),
                person.id
            ));
            continue;
        }
        if ancestors {
            out.push_str(&format!(
                "{indent}[{}] {} ({})\n",
                number.as_deref().unwrap_or("unnumbered"),
                person.display_name().bold(),
                person.id
            ));
        } else {
            out.push_str(&format!(
                "{indent}{} ({})\n",
                person.display_name().bold(),
                person.id
            ));
            // Do not select the first competing birth claim or turn an
            // approximate/ranged date into an apparently exact birth year.
            let mut dates: Vec<_> = db
                .list_events_for_person(&id)?
                .into_iter()
                .filter(|event| event.event_type == EventType::Birth)
                .map(|event| {
                    event
                        .date
                        .map(|date| date.to_string())
                        .unwrap_or_else(|| "undated".into())
                })
                .collect();
            dates.sort();
            if !dates.is_empty() {
                out.push_str(&format!("{indent}  Recorded birth: {}\n", dates.join("; ")));
            }
        }
        visits.push(LineageVisit::Leave(id.clone()));
        if depth >= max_depth {
            continue;
        }
        let ids = relationships(&id)?
            .into_iter()
            .filter_map(|rel| {
                if rel.rel_type != RelationshipType::ParentChild {
                    return None;
                }
                if ancestors && rel.person2_id == id {
                    Some(rel.person1_id)
                } else if !ancestors && rel.person1_id == id {
                    Some(rel.person2_id)
                } else {
                    None
                }
            })
            .collect();
        let mut people = ordered_people(db, ids)?;
        if ancestors {
            // Stable sort preserves name/ID order within each role, while
            // conventional numbered paternal slots precede maternal slots.
            people.sort_by_key(|person| match person.sex {
                Sex::Male => 0,
                Sex::Female => 1,
                Sex::Unknown => 2,
            });
        }
        let unique_slots = people.len() <= 2
            && people.iter().filter(|p| p.sex == Sex::Male).count() <= 1
            && people.iter().filter(|p| p.sex == Sex::Female).count() <= 1
            && people.iter().all(|p| p.sex != Sex::Unknown);
        if ancestors && !people.is_empty() && !unique_slots {
            out.push_str(&format!(
                "{indent}  [Parent slots ambiguous: all recorded branches retained]\n"
            ));
        }
        for next in people.into_iter().rev() {
            let next_number = if ancestors && unique_slots {
                number
                    .as_deref()
                    .map(|n| next_ahnentafel(n, next.sex == Sex::Female))
            } else {
                None
            };
            visits.push(LineageVisit::Enter {
                id: next.id,
                depth: depth + 1,
                number: next_number,
            });
        }
    }
    Ok(())
}

// ─── family group sheet ─────────────────────────────────────────────────────

/// Generate a Family Group Sheet for a person.
///
/// Groups children by explicitly recorded co-parent links, preserving
/// separate non-biological roles and all recorded vital-event alternatives.
pub fn family_group_sheet(db: &Database, person_id: &PersonId) -> KinforgeResult<String> {
    let person = db.get_person(person_id)?;
    let mut out = String::new();

    out.push_str(&format!(
        "{}\n",
        "  Family Group Sheet  ".bold().bright_cyan().on_black()
    ));
    out.push_str(&format!("{}\n\n", "─".repeat(40).bright_black()));

    // ── Primary person ──────────────────────────────────────────────────
    out.push_str(&format!(
        "{} {}\n",
        "Subject:".cyan().bold(),
        person.display_name().bold()
    ));
    out.push_str(&format!(
        "{}  {}\n",
        "ID:     ".cyan(),
        person.id.to_string().bright_black()
    ));
    out.push_str(&format!(
        "{}  {}\n",
        "Sex:    ".cyan(),
        fmt_sex(&person.sex)
    ));
    append_vital_events(db, person_id, &mut out)?;

    let rels = db.list_relationships_for_person(person_id)?;

    let spouses = ordered_people(
        db,
        rels.iter()
            .filter(|r| r.rel_type == RelationshipType::Spouse)
            .map(|r| {
                if r.person1_id == *person_id {
                    r.person2_id.clone()
                } else {
                    r.person1_id.clone()
                }
            })
            .collect(),
    )?;
    let children = ordered_people(
        db,
        rels.iter()
            .filter(|r| r.rel_type == RelationshipType::ParentChild && r.person1_id == *person_id)
            .map(|r| r.person2_id.clone())
            .collect(),
    )?;
    // Each partner's family is shown separately. A child appears under a
    // partner only when both recorded biological parent-child links exist.
    // A marriage alone never implies parentage. Competing recorded links
    // remain visible in each applicable group.
    let mut grouped = std::collections::HashSet::new();
    for spouse in &spouses {
        out.push_str(&format!(
            "\nSpouse / partner: {} ({})\n",
            spouse.display_name().bold(),
            spouse.id
        ));
        append_vital_events(db, &spouse.id, &mut out)?;
        let spouse_children: std::collections::HashSet<_> = db
            .list_relationships_for_person(&spouse.id)?
            .into_iter()
            .filter(|r| r.rel_type == RelationshipType::ParentChild && r.person1_id == spouse.id)
            .map(|r| r.person2_id)
            .collect();
        out.push_str("  Recorded shared biological children:\n");
        let mut count = 0;
        for child in &children {
            if spouse_children.contains(&child.id) {
                grouped.insert(child.id.clone());
                count += 1;
                append_family_child(db, child, &mut out)?;
            }
        }
        if count == 0 {
            out.push_str("    None recorded.\n");
        }
    }
    out.push_str("\nBiological children not assigned to a recorded partner group:\n");
    let mut count = 0;
    for child in &children {
        if !grouped.contains(&child.id) {
            count += 1;
            append_family_child(db, child, &mut out)?;
        }
    }
    if count == 0 {
        out.push_str("    None recorded.\n");
    }
    // Other explicit family roles are intentionally not collapsed into
    // biological children. Preserve each distinct typed link and its notes.
    let mut other: Vec<_> = rels
        .iter()
        .filter(|rel| {
            rel.person1_id == *person_id
                && matches!(
                    rel.rel_type,
                    RelationshipType::AdoptiveParent
                        | RelationshipType::StepParent
                        | RelationshipType::Foster
                        | RelationshipType::Godparent
                )
        })
        .collect();
    other.sort_by_cached_key(|rel| {
        (
            rel.rel_type.to_string(),
            rel.person2_id.as_str(),
            rel.id.as_str(),
        )
    });
    if !other.is_empty() {
        out.push_str("\nOther recorded child / godchild relationships:\n");
        for rel in other {
            let child = db.get_person(&rel.person2_id)?;
            let role = match rel.rel_type {
                RelationshipType::AdoptiveParent => "Adopted child",
                RelationshipType::StepParent => "Stepchild",
                RelationshipType::Foster => "Foster child",
                RelationshipType::Godparent => "Godchild",
                _ => unreachable!(),
            };
            out.push_str(&format!("  {role}:\n"));
            append_family_child(db, &child, &mut out)?;
            if let Some(notes) = &rel.notes {
                out.push_str(&format!("         Relationship notes: {notes}\n"));
            }
        }
    }
    out.push_str(
        "\nRecorded group membership is not proof of parentage; compare source evidence.\n",
    );
    out.push('\n');
    Ok(out)
}

fn append_family_child(db: &Database, child: &Person, out: &mut String) -> KinforgeResult<()> {
    out.push_str(&format!(
        "    {} ({})\n",
        child.display_name().bold(),
        child.id
    ));
    append_vital_events(db, &child.id, out)
}

// ─── timeline report ─────────────────────────────────────────────────────────

/// Generate a chronological timeline of all recorded events for a person.
pub fn timeline_report(db: &Database, person_id: &PersonId) -> KinforgeResult<String> {
    let person = db.get_person(person_id)?;
    let mut events = db.list_events_for_person(person_id)?;
    let mut out = String::new();

    let header = format!("  Timeline: {}  ", person.display_name());
    out.push_str(&format!("{}\n", header.bold().bright_cyan().on_black()));
    out.push_str(&format!("{}\n\n", "─".repeat(header.len()).bright_black()));

    if events.is_empty() {
        out.push_str(&format!("{}\n", "No events recorded.".bright_black()));
        return Ok(out);
    }

    // Sort: events with a date first (chronologically), undated last.
    events.sort_by(|a, b| {
        let key = |e: &Event| -> Option<CivilDate> {
            e.date.as_ref().and_then(|d| match d {
                EventDate::Exact(nd)
                | EventDate::Approximate(nd)
                | EventDate::Before(nd)
                | EventDate::After(nd)
                | EventDate::Between(nd, _) => Some(*nd),
                EventDate::Unknown | EventDate::Verbatim(_) => None,
            })
        };
        match (key(a), key(b)) {
            (Some(da), Some(db)) => da.cmp(&db),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => std::cmp::Ordering::Equal,
        }
    });

    for e in &events {
        let date_str = e
            .date
            .as_ref()
            .map(|d| d.to_string().yellow().to_string())
            .unwrap_or_else(|| "undated".bright_black().to_string());
        let place_str = e
            .place_id
            .as_ref()
            .and_then(|pid| db.get_place(pid).ok())
            .map(|pl| format!(" @ {}", pl.name.green()))
            .unwrap_or_default();
        let notes_str = e
            .notes
            .as_deref()
            .map(|n| format!(" {}", format!("[{}]", n).bright_black()))
            .unwrap_or_default();
        out.push_str(&format!(
            "  {:<12} {}{}{}\n",
            e.event_type.to_string().bright_cyan(),
            date_str,
            place_str,
            notes_str
        ));
    }

    out.push('\n');
    Ok(out)
}

/// Append birth, death, marriage, baptism, burial events indented under the entry.
fn append_vital_events(
    db: &Database,
    person_id: &PersonId,
    out: &mut String,
) -> KinforgeResult<()> {
    let mut events = db.list_events_for_person(person_id)?;
    events.sort_by_cached_key(|event| {
        (
            event.date.as_ref().map(|date| date.to_string()),
            event.id.as_str(),
        )
    });
    let vital_types = [
        EventType::Birth,
        EventType::Baptism,
        EventType::Christening,
        EventType::AdultChristening,
        EventType::Adoption,
        EventType::Marriage,
        EventType::DivorceFiled,
        EventType::Divorce,
        EventType::Death,
        EventType::Burial,
    ];
    for vt in &vital_types {
        for e in events
            .iter()
            .filter(|e| std::mem::discriminant(&e.event_type) == std::mem::discriminant(vt))
        {
            let date_str = e
                .date
                .as_ref()
                .map(|d| d.to_string().yellow().to_string())
                .unwrap_or_else(|| "?".bright_black().to_string());
            let place_str = match &e.place_id {
                Some(id) => format!(" @ {}", db.get_place(id)?.name.green()),
                None => String::new(),
            };
            let participant = match &e.partner_id {
                Some(id) => format!(
                    "; recorded participant: {} ({id})",
                    db.get_person(id)?.display_name()
                ),
                None => String::new(),
            };
            let additional_parent = match &e.additional_parent_id {
                Some(id) => format!(
                    "; recorded additional parent: {} ({id})",
                    db.get_person(id)?.display_name()
                ),
                None => String::new(),
            };
            out.push_str(&format!(
                "         {:<10} {}{}{}{} (event {})\n",
                e.event_type.to_string().bright_cyan(),
                date_str,
                place_str,
                participant,
                additional_parent,
                e.id
            ));
            let mut citations = db.list_citations_for_event(&e.id)?;
            citations.sort_by_key(|citation| citation.id.as_str());
            for citation in citations {
                let source = db.get_source(&citation.source_id)?;
                let locator = citation.page.as_deref().unwrap_or("locator not recorded");
                out.push_str(&format!(
                    "           Source: {} ({locator}); recorded confidence: {}; citation {}\n",
                    source.title, citation.confidence, citation.id
                ));
                if let Some(notes) = citation.notes {
                    out.push_str(&format!("             Citation notes: {notes}\n"));
                }
            }
        }
    }
    Ok(())
}
// ─── sources report ──────────────────────────────────────────────────────────

/// Generate a colored list of all sources with per-source citation counts.
pub fn sources_report(db: &Database) -> KinforgeResult<String> {
    let sources = db.list_sources()?;
    let mut out = String::new();

    out.push_str(&format!(
        "{}\n\n",
        format!("  {} source(s) in database  ", sources.len())
            .bold()
            .bright_cyan()
            .on_black()
    ));

    if sources.is_empty() {
        out.push_str(&format!("{}\n", "No sources recorded.".bright_black()));
        return Ok(out);
    }

    for source in &sources {
        let citation_count = db
            .list_citations_for_source(&source.id)
            .map(|c| c.len())
            .unwrap_or(0);

        let year_str = source
            .year
            .map(|y| format!(" {}", format!("({})", y).yellow()))
            .unwrap_or_default();
        let author_str = source
            .author
            .as_deref()
            .map(|a| format!(" {}", format!("— {}", a).bright_black()))
            .unwrap_or_default();
        let cit_str = if citation_count == 0 {
            format!(" {}", "[no citations]".bright_red())
        } else {
            format!(
                " {}",
                format!("[{} citation(s)]", citation_count).bright_black()
            )
        };

        out.push_str(&format!(
            "  {} {}{}{}{}\n",
            fmt_id(&source.id.to_string()),
            source.title.bold(),
            year_str,
            author_str,
            cit_str
        ));
    }
    Ok(out)
}

// ─── narrative report ────────────────────────────────────────────────────────

/// Generate a prose-style narrative biography for a person.
pub fn narrative_report(db: &Database, person_id: &PersonId) -> KinforgeResult<String> {
    use kinforge_core::models::EventType;

    let person = db.get_person(person_id)?;
    let name = person.display_name();
    let events = db.list_events_for_person(person_id)?;
    let relationships = db.list_relationships_for_person(person_id)?;

    let mut out = String::new();
    out.push_str(&format!(
        "\n{}\n{}\n\n",
        format!("  Narrative Biography: {}  ", name)
            .bold()
            .bright_cyan()
            .on_black(),
        "─".repeat(60).bright_black()
    ));

    // Helper: get event of given type
    let get_event = |etype: EventType| events.iter().find(|e| e.event_type == etype).cloned();

    // ── Birth sentence ────────────────────────────────────────────────────
    let birth = get_event(EventType::Birth);
    let baptism = get_event(EventType::Baptism);

    let pronoun = match person.sex {
        kinforge_core::models::Sex::Male => "He",
        kinforge_core::models::Sex::Female => "She",
        kinforge_core::models::Sex::Unknown => "They",
    };

    if let Some(ref b) = birth {
        let date_str = b.date.as_ref().map(format_date_prose).unwrap_or_default();
        let place_str = if let Some(ref pid) = b.place_id {
            db.get_place(pid)
                .ok()
                .map(|p| format!(" in {}", p.name))
                .unwrap_or_default()
        } else {
            String::new()
        };
        out.push_str(&format!(
            "{} was born{}{}.  ",
            name.bold(),
            if date_str.is_empty() {
                String::new()
            } else {
                format!(" {}", date_str)
            },
            place_str
        ));
    } else {
        out.push_str(&format!("{} was born on an unknown date.  ", name.bold()));
    }

    if let Some(ref bap) = baptism {
        let date_str = bap.date.as_ref().map(format_date_prose).unwrap_or_default();
        let place_str = if let Some(ref pid) = bap.place_id {
            db.get_place(pid)
                .ok()
                .map(|p| format!(" at {}", p.name))
                .unwrap_or_default()
        } else {
            String::new()
        };
        out.push_str(&format!(
            "{} was baptised{}{}.",
            pronoun,
            if date_str.is_empty() {
                String::new()
            } else {
                format!(" {}", date_str)
            },
            place_str
        ));
    }
    out.push('\n');

    // ── Parents ───────────────────────────────────────────────────────────
    let parent_rels: Vec<_> = relationships
        .iter()
        .filter(|r| {
            (r.rel_type == kinforge_core::models::RelationshipType::ParentChild
                || r.rel_type == kinforge_core::models::RelationshipType::AdoptiveParent)
                && r.person2_id == *person_id
        })
        .collect();

    if !parent_rels.is_empty() {
        let parent_names: Vec<String> = parent_rels
            .iter()
            .filter_map(|r| {
                db.get_person(&r.person1_id).ok().map(|p| {
                    if r.rel_type == kinforge_core::models::RelationshipType::AdoptiveParent {
                        format!("{} (adoptive)", p.display_name())
                    } else {
                        p.display_name()
                    }
                })
            })
            .collect();
        out.push_str(&format!(
            "{} was the child of {}.\n",
            pronoun,
            join_names(&parent_names)
        ));
    }

    // ── Marriages ─────────────────────────────────────────────────────────
    let spouse_rels: Vec<_> = relationships
        .iter()
        .filter(|r| r.rel_type == kinforge_core::models::RelationshipType::Spouse)
        .collect();

    for rel in &spouse_rels {
        let spouse_id = if rel.person1_id == *person_id {
            &rel.person2_id
        } else {
            &rel.person1_id
        };
        if let Ok(spouse) = db.get_person(spouse_id) {
            // Look for marriage event near this — for simplicity, emit a generic sentence
            out.push_str(&format!(
                "{} married {}.\n",
                pronoun,
                spouse.display_name().bold()
            ));
        }
    }

    // ── Children ──────────────────────────────────────────────────────────
    let child_rels: Vec<_> = relationships
        .iter()
        .filter(|r| {
            r.rel_type == kinforge_core::models::RelationshipType::ParentChild
                && r.person1_id == *person_id
        })
        .collect();

    if !child_rels.is_empty() {
        let child_names: Vec<String> = child_rels
            .iter()
            .filter_map(|r| db.get_person(&r.person2_id).ok().map(|p| p.display_name()))
            .collect();
        let count = child_names.len();
        out.push_str(&format!(
            "{} had {} {}: {}.\n",
            pronoun,
            count,
            if count == 1 { "child" } else { "children" },
            join_names(&child_names)
        ));
    }

    // ── Other events (excluding Birth/Baptism) ────────────────────────────
    let mut other_events: Vec<_> = events
        .iter()
        .filter(|e| !matches!(e.event_type, EventType::Birth | EventType::Baptism))
        .collect();
    other_events.sort_by(|a, b| {
        let key = |e: &&kinforge_core::models::Event| -> i32 {
            e.date
                .as_ref()
                .and_then(|d| {
                    use kinforge_core::models::EventDate;
                    match d {
                        EventDate::Exact(nd) | EventDate::Approximate(nd) => Some(nd.year()),
                        _ => None,
                    }
                })
                .unwrap_or(i32::MAX)
        };
        key(a).cmp(&key(b))
    });

    for event in &other_events {
        let date_str = event
            .date
            .as_ref()
            .map(format_date_prose)
            .unwrap_or_default();
        let place_str = if let Some(ref pid) = event.place_id {
            db.get_place(pid)
                .ok()
                .map(|p| format!(" in {}", p.name))
                .unwrap_or_default()
        } else {
            String::new()
        };
        let event_verb = match event.event_type {
            EventType::Death => format!(
                "{} died{}{}",
                pronoun,
                if date_str.is_empty() {
                    String::new()
                } else {
                    format!(" {}", date_str)
                },
                place_str
            ),
            EventType::Burial => format!(
                "{} was buried{}{}",
                pronoun,
                if date_str.is_empty() {
                    String::new()
                } else {
                    format!(" {}", date_str)
                },
                place_str
            ),
            EventType::Marriage => format!(
                "{} married{}{}",
                pronoun,
                if date_str.is_empty() {
                    String::new()
                } else {
                    format!(" {}", date_str)
                },
                place_str
            ),
            EventType::Divorce => format!(
                "{} was divorced{}",
                pronoun,
                if date_str.is_empty() {
                    String::new()
                } else {
                    format!(" {}", date_str)
                }
            ),
            EventType::DivorceFiled => format!(
                "A divorce filing involving {} was recorded{}{}",
                name,
                if date_str.is_empty() {
                    String::new()
                } else {
                    format!(" {}", date_str)
                },
                place_str
            ),
            EventType::Christening => format!(
                "{} was christened{}{}",
                pronoun,
                if date_str.is_empty() {
                    String::new()
                } else {
                    format!(" {}", date_str)
                },
                place_str
            ),
            EventType::AdultChristening => format!(
                "{} was christened as an adult{}{}",
                pronoun,
                if date_str.is_empty() {
                    String::new()
                } else {
                    format!(" {}", date_str)
                },
                place_str
            ),
            EventType::Emigration => format!(
                "{} emigrated{}{}",
                pronoun,
                if date_str.is_empty() {
                    String::new()
                } else {
                    format!(" {}", date_str)
                },
                place_str
            ),
            EventType::Immigration => format!(
                "{} immigrated{}{}",
                pronoun,
                if date_str.is_empty() {
                    String::new()
                } else {
                    format!(" {}", date_str)
                },
                place_str
            ),
            EventType::Census => format!(
                "{} appeared in a census{}{}",
                pronoun,
                if date_str.is_empty() {
                    String::new()
                } else {
                    format!(" {}", date_str)
                },
                place_str
            ),
            EventType::Occupation => {
                let desc = event
                    .description
                    .as_deref()
                    .or(event.notes.as_deref())
                    .unwrap_or("unknown occupation");
                format!("{} worked as {}", pronoun, desc)
            }
            EventType::Residence => format!(
                "{} resided{}{}",
                pronoun,
                if date_str.is_empty() {
                    String::new()
                } else {
                    format!(" {}", date_str)
                },
                place_str
            ),
            ref other => format!(
                "{} [{}]{}{}",
                pronoun,
                format!("{:?}", other).to_lowercase(),
                if date_str.is_empty() {
                    String::new()
                } else {
                    format!(" {}", date_str)
                },
                place_str
            ),
        };
        let notes_str = event
            .notes
            .as_deref()
            .filter(|_| event.event_type != EventType::Occupation || event.description.is_some())
            .map(|n| format!(" ({})", n))
            .unwrap_or_default();
        out.push_str(&format!("{}{}.\n", event_verb, notes_str));
    }

    // ── Notes ─────────────────────────────────────────────────────────────
    if let Some(ref notes) = person.notes {
        out.push('\n');
        out.push_str(&format!("{} {}\n", "Notes:".cyan(), notes));
    }

    out.push_str(&format!("\n{}\n", "─".repeat(60).bright_black()));
    Ok(out)
}

fn format_date_prose(date: &EventDate) -> String {
    match date {
        EventDate::Exact(nd) => format!("on {}", nd.long()),
        EventDate::Approximate(nd) => format!("around {}", nd.year_string()),
        EventDate::Before(nd) => format!("before {}", nd.year_string()),
        EventDate::After(nd) => format!("after {}", nd.year_string()),
        EventDate::Between(nd1, nd2) => {
            format!("between {} and {}", nd1.year_string(), nd2.year_string())
        }
        EventDate::Verbatim(value) => value.clone(),
        EventDate::Unknown => String::new(),
    }
}

fn join_names(names: &[String]) -> String {
    match names.len() {
        0 => String::new(),
        1 => names[0].clone(),
        2 => format!("{} and {}", names[0], names[1]),
        _ => {
            let (last, rest) = names.split_last().unwrap();
            format!("{}, and {}", rest.join(", "), last)
        }
    }
}

// ─── HTML export ─────────────────────────────────────────────────────────────

const HTML_CSS: &str = r#"
  body{font-family:Georgia,'Times New Roman',serif;max-width:1100px;margin:0 auto;padding:24px 16px;background:#f9f7f4;color:#222;line-height:1.5}
  h1{font-size:2em;border-bottom:3px solid #8b6a3e;padding-bottom:.3em;color:#4a3520;margin-bottom:.3em}
  h2{font-size:1.3em;color:#6b4c2a;margin:2em 0 .4em;border-bottom:1px solid #d4c4a8;padding-bottom:.2em}
  h3{font-size:1.1em;color:#4a3520;margin:0 0 6px}
  .subtitle{color:#888;font-size:.9em;margin-bottom:2em}
  #toc{background:#fff8f0;border:1px solid #d4c4a8;border-radius:4px;padding:16px;margin-bottom:2em}
  #toc h2{margin:0 0 .5em;border:none}
  #toc table{border-collapse:collapse;width:100%}
  #toc th{background:#8b6a3e;color:#fff;text-align:left;padding:5px 10px;font-size:.85em}
  #toc td{padding:4px 10px;font-size:.87em;border-bottom:1px solid #ede4d4}
  #toc tr:hover td{background:#fff3e0}
  .person-card{background:#fff;border:1px solid #d4c4a8;border-radius:6px;padding:18px 20px;margin:18px 0;box-shadow:0 1px 3px rgba(0,0,0,.06)}
  .person-id{font-family:monospace;font-size:.72em;color:#bbb;margin-left:8px}
  .life-dates{color:#777;font-size:.9em;margin-bottom:8px}
  .sex-male{color:#2a5a8c}.sex-female{color:#8c2a5a}.sex-unknown{color:#777}
  table.events{border-collapse:collapse;width:100%;margin:8px 0 12px;font-size:.87em}
  table.events th{background:#f0e8d8;text-align:left;padding:4px 8px;color:#5a3a10}
  table.events td{padding:4px 8px;border-bottom:1px solid #ede4d4;vertical-align:top}
  .rel-section{margin:8px 0 0;font-size:.88em}
  .rel-section strong{color:#6b4c2a}
  .rel-item{display:inline-block;margin:2px 4px 2px 0}
  a{color:#8b4513;text-decoration:none}
  a:hover{text-decoration:underline;color:#c06a20}
  .badge{display:inline-block;padding:1px 7px;border-radius:10px;font-size:.75em;font-family:monospace;background:#ede4d4;color:#6b4c2a;border:1px solid #d4c4a8}
  .notes{font-style:italic;color:#888;font-size:.85em;margin-top:6px}
  .no-events{color:#bbb;font-size:.85em;font-style:italic}
  footer{margin-top:3em;padding-top:1em;border-top:1px solid #d4c4a8;font-size:.8em;color:#aaa;text-align:center}
"#;

/// Export all data as a self-contained single-file HTML document.
pub fn html_export(db: &Database) -> KinforgeResult<String> {
    use kinforge_core::calendar::local_today;
    use kinforge_core::models::{EventType, Sex};

    let people = db.list_people()?;
    let today = local_today().long();

    let mut out = String::with_capacity(65536);

    // ── Head ──────────────────────────────────────────────────────────────
    out.push_str(&format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="UTF-8">
<meta name="viewport" content="width=device-width,initial-scale=1.0">
<title>Kinforge Family History</title>
<style>{}</style>
</head>
<body>
<h1>Family History Report</h1>
<p class="subtitle">Generated by Kinforge &bull; {} &bull; {} people</p>
"#,
        HTML_CSS,
        html_escape(&today),
        people.len()
    ));

    // ── Index table ───────────────────────────────────────────────────────
    out.push_str(
        r#"<div id="toc"><h2>Index of People</h2>
<table>
<tr><th>Name</th><th>Sex</th><th>Born</th><th>Died</th></tr>
"#,
    );

    for p in &people {
        let name = p.display_name();
        let anchor = format!("p-{}", p.id.as_str().replace('-', ""));
        let sex_class = match p.sex {
            Sex::Male => "sex-male",
            Sex::Female => "sex-female",
            Sex::Unknown => "sex-unknown",
        };
        let sex_label = match p.sex {
            Sex::Male => "M",
            Sex::Female => "F",
            Sex::Unknown => "?",
        };
        let events = db.list_events_for_person(&p.id).unwrap_or_default();
        let birth_yr = events
            .iter()
            .find(|e| e.event_type == EventType::Birth)
            .and_then(|e| e.date.as_ref())
            .and_then(year_from_date)
            .unwrap_or_default();
        let death_yr = events
            .iter()
            .find(|e| e.event_type == EventType::Death)
            .and_then(|e| e.date.as_ref())
            .and_then(year_from_date)
            .unwrap_or_default();

        out.push_str(&format!(
            "<tr><td><a href=\"#{anchor}\">{name}</a></td>\
             <td class=\"{sex_class}\">{sex_label}</td>\
             <td>{birth_yr}</td><td>{death_yr}</td></tr>\n",
            anchor = anchor,
            name = html_escape(&name),
            sex_class = sex_class,
            sex_label = sex_label,
            birth_yr = html_escape(&birth_yr),
            death_yr = html_escape(&death_yr),
        ));
    }
    out.push_str("</table></div>\n");

    // ── Per-person cards ──────────────────────────────────────────────────
    out.push_str("<h2>People</h2>\n");

    for p in &people {
        let name = p.display_name();
        let anchor = format!("p-{}", p.id.as_str().replace('-', ""));
        let events = db.list_events_for_person(&p.id).unwrap_or_default();
        let relationships = db.list_relationships_for_person(&p.id).unwrap_or_default();

        let birth_yr = events
            .iter()
            .find(|e| e.event_type == EventType::Birth)
            .and_then(|e| e.date.as_ref())
            .and_then(year_from_date);
        let death_yr = events
            .iter()
            .find(|e| e.event_type == EventType::Death)
            .and_then(|e| e.date.as_ref())
            .and_then(year_from_date);

        let life_dates = match (birth_yr, death_yr) {
            (Some(b), Some(d)) => format!("{} – {}", b, d),
            (Some(b), None) => format!("b. {}", b),
            (None, Some(d)) => format!("d. {}", d),
            (None, None) => String::new(),
        };

        let sex_class = match p.sex {
            Sex::Male => "sex-male",
            Sex::Female => "sex-female",
            Sex::Unknown => "sex-unknown",
        };

        out.push_str(&format!(
            "<div class=\"person-card\" id=\"{anchor}\">\
             <h3><span class=\"{sex_class}\">{name}</span>\
             <span class=\"person-id\">{short_id}</span></h3>\n",
            anchor = anchor,
            sex_class = sex_class,
            name = html_escape(&name),
            short_id = &p.id.as_str()[..8],
        ));

        if !life_dates.is_empty() {
            out.push_str(&format!(
                "<div class=\"life-dates\">{}</div>\n",
                html_escape(&life_dates)
            ));
        }

        // Events table
        if events.is_empty() {
            out.push_str("<p class=\"no-events\">No events recorded.</p>\n");
        } else {
            out.push_str("<table class=\"events\"><tr><th>Event</th><th>Date</th><th>Place</th><th>Notes</th></tr>\n");
            for e in &events {
                let date_str = e
                    .date
                    .as_ref()
                    .map(|d| {
                        use kinforge_core::models::EventDate;
                        match d {
                            EventDate::Exact(nd) => nd.short(),
                            EventDate::Approximate(nd) => format!("c. {}", nd.year_string()),
                            EventDate::Before(nd) => format!("bef. {}", nd.year_string()),
                            EventDate::After(nd) => format!("aft. {}", nd.year_string()),
                            EventDate::Between(n1, n2) => {
                                format!("{}/{}", n1.year_string(), n2.year_string())
                            }
                            EventDate::Verbatim(value) => value.clone(),
                            EventDate::Unknown => String::new(),
                        }
                    })
                    .unwrap_or_default();
                let place_str = e
                    .place_id
                    .as_ref()
                    .and_then(|pid| db.get_place(pid).ok())
                    .map(|pl| pl.name.clone())
                    .unwrap_or_default();
                out.push_str(&format!(
                    "<tr><td>{etype}</td><td>{date}</td><td>{place}</td><td>{notes}</td></tr>\n",
                    etype = html_escape(&e.event_type.to_string()),
                    date = html_escape(&date_str),
                    place = html_escape(&place_str),
                    notes = html_escape(e.notes.as_deref().unwrap_or("")),
                ));
            }
            out.push_str("</table>\n");
        }

        // Relationships
        if !relationships.is_empty() {
            out.push_str("<div class=\"rel-section\"><strong>Relationships:</strong> ");
            for rel in &relationships {
                let other_id = if rel.person1_id == p.id {
                    &rel.person2_id
                } else {
                    &rel.person1_id
                };
                let other_anchor = format!("p-{}", other_id.as_str().replace('-', ""));
                let other_name = db
                    .get_person(other_id)
                    .map(|op| op.display_name())
                    .unwrap_or_else(|_| other_id.to_string());
                let rel_label = rel.rel_type.to_string();
                out.push_str(&format!(
                    "<span class=\"rel-item\"><span class=\"badge\">{rel}</span> \
                     <a href=\"#{anchor}\">{name}</a></span>",
                    rel = html_escape(&rel_label),
                    anchor = other_anchor,
                    name = html_escape(&other_name),
                ));
            }
            out.push_str("</div>\n");
        }

        // Person notes
        if let Some(ref notes) = p.notes {
            out.push_str(&format!(
                "<div class=\"notes\">{}</div>\n",
                html_escape(notes)
            ));
        }

        out.push_str("</div>\n");
    }

    // ── Footer ────────────────────────────────────────────────────────────
    out.push_str(&format!(
        "<footer>Kinforge Family History &bull; {} people &bull; Generated {}</footer>\n\
         </body>\n</html>\n",
        people.len(),
        html_escape(&today)
    ));

    Ok(out)
}

// ─── places report ──────────────────────────────────────────────────────────

/// Generate a colored list of all places, sorted by number of linked events (descending).
pub fn places_report(db: &Database) -> KinforgeResult<String> {
    use std::collections::HashMap;

    let places = db.list_places()?;
    let all_events = db.list_all_events()?;

    // Count events per place
    let mut event_counts: HashMap<String, usize> = HashMap::new();
    for ev in &all_events {
        if let Some(ref pid) = ev.place_id {
            *event_counts.entry(pid.to_string()).or_insert(0) += 1;
        }
    }

    let mut place_rows: Vec<_> = places
        .iter()
        .map(|p| {
            let count = event_counts.get(&p.id.to_string()).copied().unwrap_or(0);
            (p, count)
        })
        .collect();
    place_rows.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.name.cmp(&b.0.name)));

    let mut out = String::new();
    out.push_str(&format!(
        "{}\n\n",
        format!(
            "  {} place{} in database  ",
            places.len(),
            if places.len() == 1 { "" } else { "s" }
        )
        .bold()
        .bright_cyan()
        .on_black()
    ));

    if place_rows.is_empty() {
        out.push_str(&format!("{}\n", "  (no places recorded)".bright_black()));
        return Ok(out);
    }

    for (place, count) in &place_rows {
        let coord_str = match (place.latitude, place.longitude) {
            (Some(lat), Some(lon)) => {
                format!(" {}", format!("({:.4}°, {:.4}°)", lat, lon).bright_black())
            }
            _ => String::new(),
        };
        let parent_str = if let Some(ref par_id) = place.parent_id {
            db.get_place(par_id)
                .map(|par| format!(" ∈ {}", par.name.bright_black()))
                .unwrap_or_default()
        } else {
            String::new()
        };
        let count_str = if *count > 0 {
            format!(
                "  {}",
                format!("{} event{}", count, if *count == 1 { "" } else { "s" }).yellow()
            )
        } else {
            format!("  {}", "no events".bright_black())
        };
        out.push_str(&format!(
            "  {} {}{}{}{}\n",
            fmt_id(&place.id.to_string()),
            place.name.bold(),
            parent_str,
            coord_str,
            count_str,
        ));
    }
    Ok(out)
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#x27;")
}

// ─── global timeline report ─────────────────────────────────────────────────

/// Chronological timeline of all events across the database, with person names.
pub fn global_timeline_report(db: &Database, limit: usize) -> KinforgeResult<String> {
    let mut all_events = db.list_all_events()?;
    let mut out = String::new();

    // Sort: dated events chronologically, undated at end
    all_events.sort_by(|a, b| {
        let key = |e: &Event| -> Option<CivilDate> {
            e.date.as_ref().and_then(|d| match d {
                EventDate::Exact(nd)
                | EventDate::Approximate(nd)
                | EventDate::Before(nd)
                | EventDate::After(nd)
                | EventDate::Between(nd, _) => Some(*nd),
                EventDate::Unknown | EventDate::Verbatim(_) => None,
            })
        };
        match (key(a), key(b)) {
            (Some(da), Some(db)) => da.cmp(&db),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => std::cmp::Ordering::Equal,
        }
    });

    let total = all_events.len();
    let shown = total.min(limit);

    out.push_str(&format!(
        "{}\n{}\n\n",
        format!("  Global Timeline ({} events, showing {})  ", total, shown)
            .bold()
            .bright_cyan()
            .on_black(),
        "─".repeat(44).bright_black()
    ));

    for e in all_events.iter().take(limit) {
        let person_name = db
            .get_person(&e.person_id)
            .map(|p| p.display_name())
            .unwrap_or_else(|_| e.person_id.to_string());
        let date_str = e
            .date
            .as_ref()
            .map(|d| d.to_string().yellow().to_string())
            .unwrap_or_else(|| "undated".bright_black().to_string());
        let place_str = e
            .place_id
            .as_ref()
            .and_then(|pid| db.get_place(pid).ok())
            .map(|pl| format!(" @ {}", pl.name.green()))
            .unwrap_or_default();
        out.push_str(&format!(
            "  {:<12} {}  {}  {}{}\n",
            e.event_type.to_string().bright_cyan(),
            date_str,
            person_name.bold(),
            "",
            place_str
        ));
    }

    if total > limit {
        out.push_str(&format!(
            "\n  {} more events not shown (use --limit to increase)\n",
            (total - limit).to_string().bright_black()
        ));
    }

    Ok(out)
}

// ─── summary report ─────────────────────────────────────────────────────────

/// One-page compact summary: counts, completeness metrics, top surnames, top event types.
pub fn summary_report(db: &Database) -> KinforgeResult<String> {
    let people = db.list_people()?;
    let all_events = db.list_all_events()?;
    let sources = db.list_sources()?;
    let places = db.list_places()?;
    let stats = db.stats()?;

    let mut out = String::new();

    // Header
    out.push_str(&format!(
        "{}\n{}\n\n",
        "  Family History Summary  ".bold().bright_cyan().on_black(),
        "─".repeat(30).bright_black()
    ));

    // Record counts
    let rows: &[(&str, u64)] = &[
        ("People", stats.people),
        ("Events", stats.events),
        ("Relationships", stats.relationships),
        ("Places", stats.places),
        ("Sources", stats.sources),
        ("Citations", stats.citations),
    ];
    for (label, count) in rows {
        out.push_str(&format!(
            "  {:<22} {}\n",
            label.cyan(),
            count.to_string().bold().yellow()
        ));
    }

    // Derived metrics
    if stats.people > 0 {
        let avg = stats.events as f64 / stats.people as f64;
        out.push_str(&format!(
            "  {:<22} {}\n",
            "Avg events / person".cyan(),
            format!("{:.1}", avg).bold()
        ));
    }
    if let Some(pct) = (stats.citations as u128 * 100).checked_div(stats.events as u128) {
        out.push_str(&format!(
            "  {:<22} {}\n",
            "Citation coverage".cyan(),
            format!("{}%", pct).bold()
        ));
    }
    let _ = places;

    // Top 5 surnames
    let mut surname_counts: std::collections::HashMap<String, usize> =
        std::collections::HashMap::new();
    for p in &people {
        if let Some(sn) = p.names.first().and_then(|n| n.surname.as_deref()) {
            if !sn.is_empty() {
                *surname_counts.entry(sn.to_string()).or_insert(0) += 1;
            }
        }
    }
    if !surname_counts.is_empty() {
        out.push_str(&format!("\n{}\n", "Top Surnames:".bold().cyan()));
        let mut surnames: Vec<(&String, &usize)> = surname_counts.iter().collect();
        surnames.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
        for (name, count) in surnames.iter().take(5) {
            out.push_str(&format!(
                "  {:>4}  {}\n",
                count.to_string().yellow().bold(),
                name.bold()
            ));
        }
    }

    // Top 5 event types
    let mut type_counts: std::collections::HashMap<String, usize> =
        std::collections::HashMap::new();
    for e in &all_events {
        *type_counts.entry(e.event_type.to_string()).or_insert(0) += 1;
    }
    if !type_counts.is_empty() {
        out.push_str(&format!("\n{}\n", "Top Event Types:".bold().cyan()));
        let mut types: Vec<(&String, &usize)> = type_counts.iter().collect();
        types.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
        for (etype, count) in types.iter().take(5) {
            out.push_str(&format!(
                "  {:>4}  {}\n",
                count.to_string().yellow().bold(),
                etype.bold()
            ));
        }
    }

    // Source overview
    if !sources.is_empty() {
        out.push_str(&format!(
            "\n{} {}\n",
            "Sources:".cyan().bold(),
            format!("{} record(s)", sources.len()).bright_black()
        ));
        for s in sources.iter().take(5) {
            out.push_str(&format!("  • {}\n", s.title.bold()));
        }
        if sources.len() > 5 {
            out.push_str(&format!(
                "  {} more…\n",
                (sources.len() - 5).to_string().bright_black()
            ));
        }
    }

    Ok(out)
}

// ─── census report ───────────────────────────────────────────────────────────

/// Snapshot of people likely alive at each US decennial census year 1790–1940.
///
/// "Likely alive" = born on or before the census year AND (no death event, OR
/// death year >= census year).
pub fn census_report(db: &Database) -> KinforgeResult<String> {
    const CENSUS_YEARS: &[i32] = &[
        1790, 1800, 1810, 1820, 1830, 1840, 1850, 1860, 1870, 1880, 1890, 1900, 1910, 1920, 1930,
        1940,
    ];

    let people = db.list_people()?;

    // For each person, gather birth year and death year from their events
    struct PersonSnapshot {
        name: String,
        birth_year: Option<i32>,
        death_year: Option<i32>,
    }

    let mut snapshots: Vec<PersonSnapshot> = Vec::with_capacity(people.len());
    for person in &people {
        let events = db.list_events_for_person(&person.id)?;
        let birth_year = events
            .iter()
            .find(|e| matches!(e.event_type, EventType::Birth))
            .and_then(|e| e.date.as_ref())
            .and_then(|d| match d {
                EventDate::Exact(nd) | EventDate::Approximate(nd) => Some(nd.year()),
                _ => None,
            });
        let death_year = events
            .iter()
            .find(|e| matches!(e.event_type, EventType::Death))
            .and_then(|e| e.date.as_ref())
            .and_then(|d| match d {
                EventDate::Exact(nd) | EventDate::Approximate(nd) => Some(nd.year()),
                _ => None,
            });
        snapshots.push(PersonSnapshot {
            name: person.display_name(),
            birth_year,
            death_year,
        });
    }

    let mut out = String::new();
    out.push_str(&format!(
        "{}\n{}\n\n",
        "  US Census Snapshots (1790–1940)  "
            .bold()
            .bright_cyan()
            .on_black(),
        "─".repeat(38).bright_black()
    ));

    for &year in CENSUS_YEARS {
        let alive: Vec<&PersonSnapshot> = snapshots
            .iter()
            .filter(|p| {
                let born_before = p.birth_year.map(|by| by <= year).unwrap_or(false);
                let not_dead = p.death_year.map(|dy| dy >= year).unwrap_or(true);
                born_before && not_dead
            })
            .collect();

        if alive.is_empty() {
            continue;
        }

        out.push_str(&format!(
            "  {} {}\n",
            year.to_string().bold().cyan(),
            format!("({} people)", alive.len()).bright_black()
        ));
        for p in &alive {
            let birth = p.birth_year.map(|y| format!("b.{}", y)).unwrap_or_default();
            let death = p
                .death_year
                .map(|y| format!(" d.{}", y))
                .unwrap_or_default();
            out.push_str(&format!(
                "    {}  {}{}\n",
                p.name.bold(),
                birth.bright_black(),
                death.bright_black()
            ));
        }
        out.push('\n');
    }

    if out.lines().count() <= 3 {
        out.push_str(&format!(
            "  {}\n",
            "(no people with birth years in 1790–1940 range)".bright_black()
        ));
    }

    Ok(out)
}

// ─── birthdays report ────────────────────────────────────────────────────────

/// Annual birthday reference: all people with known birth month+day, sorted by month then day.
pub fn birthdays_report(db: &Database) -> KinforgeResult<String> {
    let people = db.list_people()?;
    let mut entries: Vec<(u32, u32, i32, String, Option<String>)> = Vec::new();
    // (month, day, birth_year, display_name, place_name)

    for person in &people {
        let events = db.list_events_for_person(&person.id)?;
        if let Some(birth) = events
            .iter()
            .find(|e| matches!(e.event_type, EventType::Birth))
        {
            if let Some(nd) = birth.date.as_ref().and_then(|d| match d {
                EventDate::Exact(nd) | EventDate::Approximate(nd) => Some(*nd),
                _ => None,
            }) {
                let place_name = birth
                    .place_id
                    .as_ref()
                    .and_then(|pid| db.get_place(pid).ok())
                    .map(|pl| pl.name);
                entries.push((
                    nd.month(),
                    nd.day(),
                    nd.year(),
                    person.display_name(),
                    place_name,
                ));
            }
        }
    }

    entries.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));

    let month_names = [
        "",
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];

    let mut out = String::new();
    out.push_str(&format!(
        "{}\n{}\n\n",
        format!("  Birthdays ({} with known date)  ", entries.len())
            .bold()
            .bright_cyan()
            .on_black(),
        "─".repeat(38).bright_black()
    ));

    if entries.is_empty() {
        out.push_str(&format!(
            "  {}\n",
            "(no birth dates recorded)".bright_black()
        ));
        return Ok(out);
    }

    let mut current_month = 0u32;
    for (month, day, year, name, place) in &entries {
        if *month != current_month {
            current_month = *month;
            out.push_str(&format!(
                "\n  {}\n",
                month_names[*month as usize].bold().cyan()
            ));
        }
        let place_str = place
            .as_deref()
            .map(|p| format!("  @ {}", p.green()))
            .unwrap_or_default();
        out.push_str(&format!(
            "    {:>2}  {}  {}{}\n",
            day.to_string().yellow().bold(),
            name.bold(),
            year.to_string().bright_black(),
            place_str
        ));
    }

    Ok(out)
}

// ─── missing data report ────────────────────────────────────────────────────

/// People missing key genealogical data: no birth date, unknown sex, or no
/// events at all.
pub fn missing_data_report(db: &Database) -> KinforgeResult<String> {
    let people = db.list_people()?;

    struct Row {
        name: String,
        issues: Vec<&'static str>,
    }

    let mut rows: Vec<Row> = Vec::new();

    for person in &people {
        let events = db.list_events_for_person(&person.id).unwrap_or_default();
        let mut issues: Vec<&'static str> = Vec::new();

        if events.is_empty() {
            issues.push("no events");
        } else {
            let has_birth_date = events
                .iter()
                .any(|e| matches!(e.event_type, EventType::Birth) && e.date.is_some());
            if !has_birth_date {
                issues.push("no birth date");
            }
        }

        if matches!(person.sex, Sex::Unknown) {
            issues.push("unknown sex");
        }

        if !issues.is_empty() {
            rows.push(Row {
                name: person.display_name(),
                issues,
            });
        }
    }

    let mut out = String::new();
    out.push_str(&format!(
        "{}\n{}\n\n",
        format!("  Missing Data ({} people with gaps)  ", rows.len())
            .bold()
            .bright_cyan()
            .on_black(),
        "─".repeat(42).bright_black()
    ));

    if rows.is_empty() {
        out.push_str(&format!("  {}\n", "All people have complete data.".green()));
        return Ok(out);
    }

    for row in &rows {
        let issues_str = row.issues.join(", ");
        out.push_str(&format!("  {}  {}\n", row.name.bold(), issues_str.yellow()));
    }

    Ok(out)
}

// ─── surnames report ────────────────────────────────────────────────────────

/// Surname frequency analysis with decade ranges of birth years.
pub fn surnames_report(db: &Database) -> KinforgeResult<String> {
    use std::collections::HashMap;

    let people = db.list_people()?;

    // surname → (count, birth years) — count is people, years for decade range
    let mut surname_data: HashMap<String, (usize, Vec<i32>)> = HashMap::new();

    for person in &people {
        let surname = person
            .names
            .first()
            .and_then(|n| n.surname.as_deref())
            .map(|s| s.to_string());

        if let Some(sn) = surname {
            if sn.is_empty() {
                continue;
            }
            let events = db.list_events_for_person(&person.id).unwrap_or_default();
            let birth_year: Option<i32> = events
                .iter()
                .find(|e| matches!(e.event_type, EventType::Birth))
                .and_then(|e| e.date.as_ref())
                .and_then(|d| match d {
                    EventDate::Exact(nd) | EventDate::Approximate(nd) => Some(nd.year()),
                    _ => None,
                });
            let entry = surname_data.entry(sn).or_default();
            entry.0 += 1;
            if let Some(y) = birth_year {
                entry.1.push(y);
            }
        }
    }

    // sort by frequency desc, then name asc
    let mut surnames: Vec<(&String, &(usize, Vec<i32>))> = surname_data.iter().collect();
    surnames.sort_by(|a, b| b.1 .0.cmp(&a.1 .0).then(a.0.cmp(b.0)));

    let mut out = String::new();
    out.push_str(&format!(
        "{}\n{}\n\n",
        format!("  Surnames ({} distinct)  ", surnames.len())
            .bold()
            .bright_cyan()
            .on_black(),
        "─".repeat(36).bright_black()
    ));

    if surnames.is_empty() {
        out.push_str(&format!("  {}\n", "(no surnames recorded)".bright_black()));
        return Ok(out);
    }

    for (surname, (count, years)) in &surnames {
        let decade_range = if years.is_empty() {
            String::new()
        } else {
            let min_d = (years.iter().min().unwrap() / 10) * 10;
            let max_d = (years.iter().max().unwrap() / 10) * 10;
            if min_d == max_d {
                format!("  {}s", min_d.to_string().bright_black())
            } else {
                format!(
                    "  {}s\u{2013}{}s",
                    min_d.to_string().bright_black(),
                    max_d.to_string().bright_black()
                )
            }
        };
        out.push_str(&format!(
            "  {:>4}  {}{}\n",
            count.to_string().yellow().bold(),
            surname.bold(),
            decade_range
        ));
    }

    Ok(out)
}

// ─── completeness report ────────────────────────────────────────────────────

/// Per-person completeness scoring (0–10 pts), sorted lowest-first.
///
/// Points awarded:
///   2 — has birth date
///   1 — has birth place
///   1 — has known sex (not Unknown)
///   2 — has death date (only if a death event exists)
///   1 — has at least one relationship
///   2 — has at least one citation on any event
pub fn completeness_report(db: &Database) -> KinforgeResult<String> {
    let people = db.list_people()?;

    struct Entry {
        name: String,
        score: u8,
        max: u8,
        missing: Vec<&'static str>,
    }

    let mut entries: Vec<Entry> = Vec::new();

    for person in &people {
        let events = db.list_events_for_person(&person.id).unwrap_or_default();
        let rels = db
            .list_relationships_for_person(&person.id)
            .unwrap_or_default();

        let mut score = 0u8;
        let mut max = 8u8; // birth date (2) + birth place (1) + sex (1) + rels (1) + citations (2) + death date (2 if applicable)
        let mut missing: Vec<&'static str> = Vec::new();

        // Birth date (2 pts)
        let birth_evt = events
            .iter()
            .find(|e| matches!(e.event_type, EventType::Birth));
        if birth_evt.map(|e| e.date.is_some()).unwrap_or(false) {
            score += 2;
        } else {
            missing.push("birth date");
        }

        // Birth place (1 pt)
        if birth_evt.map(|e| e.place_id.is_some()).unwrap_or(false) {
            score += 1;
        } else {
            missing.push("birth place");
        }

        // Known sex (1 pt)
        if !matches!(person.sex, Sex::Unknown) {
            score += 1;
        } else {
            missing.push("known sex");
        }

        // Death date (2 pts) — only if a death event exists
        let death_evt = events
            .iter()
            .find(|e| matches!(e.event_type, EventType::Death));
        if let Some(death) = death_evt {
            max += 2;
            if death.date.is_some() {
                score += 2;
            } else {
                missing.push("death date");
            }
        }

        // Has relationship (1 pt)
        if !rels.is_empty() {
            score += 1;
        } else {
            missing.push("relationships");
        }

        // Has citation on any event (2 pts)
        let has_citation = events.iter().any(|e| {
            db.list_citations_for_event(&e.id)
                .map(|c| !c.is_empty())
                .unwrap_or(false)
        });
        if has_citation {
            score += 2;
        } else {
            missing.push("source citations");
        }

        entries.push(Entry {
            name: person.display_name(),
            score,
            max,
            missing,
        });
    }

    // Sort by score ascending (most incomplete first), then name
    entries.sort_by(|a, b| {
        let pct_a = (a.score as f32) / (a.max as f32);
        let pct_b = (b.score as f32) / (b.max as f32);
        pct_a.partial_cmp(&pct_b).unwrap().then(a.name.cmp(&b.name))
    });

    let mut out = String::new();
    out.push_str(&format!(
        "{}\n{}\n\n",
        format!("  Completeness ({} people)  ", entries.len())
            .bold()
            .bright_cyan()
            .on_black(),
        "─".repeat(38).bright_black()
    ));

    if entries.is_empty() {
        out.push_str(&format!("  {}\n", "(no people in database)".bright_black()));
        return Ok(out);
    }

    for entry in &entries {
        let pct = (entry.score as f32 / entry.max as f32 * 100.0) as u8;
        let bar_len = (pct as usize * 20) / 100;
        let bar = format!(
            "{}{}",
            "\u{2588}".repeat(bar_len),
            "\u{2591}".repeat(20 - bar_len)
        );
        let bar_styled = if pct >= 80 {
            bar.green()
        } else if pct >= 50 {
            bar.yellow()
        } else {
            bar.red()
        };
        let missing_str = if entry.missing.is_empty() {
            String::new()
        } else {
            format!("  missing: {}", entry.missing.join(", ").bright_black())
        };
        out.push_str(&format!(
            "  {} {:>3}%  {}  {}{}\n",
            entry.name.bold(),
            pct.to_string().yellow(),
            bar_styled,
            format!("{}/{}", entry.score, entry.max).bright_black(),
            missing_str
        ));
    }

    Ok(out)
}

// ─── anniversary report ─────────────────────────────────────────────────────

/// Upcoming anniversaries within `days` days from today (default 365).
///
/// Scans all birth and marriage events; computes next occurrence of the
/// month/day in the current or next calendar year, then filters to those
/// within the requested window.  Results are sorted by days-until ascending.
pub fn anniversary_report(db: &Database, days: u32) -> KinforgeResult<String> {
    use kinforge_core::calendar::local_today;

    let today = local_today();
    let window_end = today
        .checked_add_days(u64::from(days))
        .expect("date window within supported range");

    #[derive(Clone)]
    struct Hit {
        days_until: i64,
        name: String,
        event_type: String,
        original_year: i32,
        month: u32,
        day: u32,
    }

    let interesting: &[EventType] = &[EventType::Birth, EventType::Marriage];
    let people = db.list_people()?;
    let mut hits: Vec<Hit> = Vec::new();

    for person in &people {
        let events = db.list_events_for_person(&person.id).unwrap_or_default();
        for event in &events {
            if !interesting.contains(&event.event_type) {
                continue;
            }
            let (month, day, orig_year) = match &event.date {
                Some(EventDate::Exact(nd)) | Some(EventDate::Approximate(nd)) => {
                    (nd.month(), nd.day(), nd.year())
                }
                _ => continue,
            };

            // Next occurrence this calendar year or next
            let this_year = today.year();
            let candidate = CivilDate::from_ymd_opt(this_year, month, day)
                .unwrap_or_else(|| CivilDate::from_ymd_opt(this_year, month, day - 1).unwrap());
            let next_occ = if candidate >= today {
                candidate
            } else {
                CivilDate::from_ymd_opt(this_year + 1, month, day).unwrap_or_else(|| {
                    CivilDate::from_ymd_opt(this_year + 1, month, day - 1).unwrap()
                })
            };

            if next_occ <= window_end {
                let days_until = next_occ.days_since(today);
                hits.push(Hit {
                    days_until,
                    name: person.display_name(),
                    event_type: event.event_type.to_string(),
                    original_year: orig_year,
                    month,
                    day,
                });
            }
        }
    }

    hits.sort_by_key(|h| h.days_until);

    let mut out = String::new();
    out.push_str(&format!(
        "{}\n{}\n\n",
        format!(
            "  Upcoming Anniversaries — next {} days ({} found)  ",
            days,
            hits.len()
        )
        .bold()
        .bright_cyan()
        .on_black(),
        "─".repeat(52).bright_black()
    ));

    if hits.is_empty() {
        out.push_str(&format!("  {}\n", "(none found in window)".bright_black()));
        return Ok(out);
    }

    let month_names = [
        "", "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];

    for hit in &hits {
        let in_label = if hit.days_until == 0 {
            "today".green().bold().to_string()
        } else if hit.days_until == 1 {
            "tomorrow".yellow().to_string()
        } else {
            format!("{} days", hit.days_until).normal().to_string()
        };
        let years_since = today.year() - hit.original_year;
        let yrs_label = if years_since > 0 {
            format!("  ({}yr)", years_since).bright_black().to_string()
        } else {
            String::new()
        };
        out.push_str(&format!(
            "  {:>9}  {} {:>2}  {}  {}{}\n",
            in_label,
            month_names[hit.month as usize].cyan(),
            hit.day.to_string().cyan(),
            hit.name.bold(),
            hit.event_type.bright_black(),
            yrs_label
        ));
    }

    Ok(out)
}

#[cfg(test)]
mod family_report_integrity_tests {
    use super::*;

    fn person(db: &Database, name: &str, sex: Sex) -> PersonId {
        let mut person = Person::new(sex);
        person.names.push(PersonName {
            given: Some(name.into()),
            surname: None,
            name_type: NameType::Birth,
            prefix: None,
            suffix: None,
        });
        db.insert_person(&person).unwrap();
        person.id
    }

    fn link(db: &Database, kind: RelationshipType, from: &PersonId, to: &PersonId) {
        db.insert_relationship(&Relationship::new(kind, from.clone(), to.clone()))
            .unwrap();
    }

    #[test]
    fn maternal_only_ancestor_retains_maternal_slot() {
        let db = Database::open_in_memory().unwrap();
        let root = person(&db, "Root", Sex::Unknown);
        let mother = person(&db, "Mother", Sex::Female);
        let grandfather = person(&db, "MaternalGrandfather", Sex::Male);
        link(&db, RelationshipType::ParentChild, &mother, &root);
        link(&db, RelationshipType::ParentChild, &grandfather, &mother);
        let report = ancestor_report(&db, &root, 2).unwrap();
        assert!(report
            .lines()
            .any(|l| l.contains("[3]") && l.contains("Mother")));
        assert!(report
            .lines()
            .any(|l| l.contains("[6]") && l.contains("MaternalGrandfather")));
        assert!(!report.lines().any(|l| l.contains("[2]")));
    }

    #[test]
    fn competing_and_unknown_parents_stay_visible_without_false_numbers() {
        let db = Database::open_in_memory().unwrap();
        let root = person(&db, "Root", Sex::Unknown);
        let first = person(&db, "CandidateOne", Sex::Male);
        let second = person(&db, "CandidateTwo", Sex::Male);
        let unknown = person(&db, "CandidateThree", Sex::Unknown);
        for candidate in [&first, &second, &unknown] {
            link(&db, RelationshipType::ParentChild, candidate, &root);
        }
        let report = ancestor_report(&db, &root, 1).unwrap();
        for name in ["CandidateOne", "CandidateTwo", "CandidateThree"] {
            assert!(report
                .lines()
                .any(|l| l.contains("[unnumbered]") && l.contains(name)));
        }
        assert!(report.contains("Parent slots ambiguous"));
        assert!(!report.contains("[2]"));
        assert!(!report.contains("[3]"));
    }

    #[test]
    fn pedigree_collapse_is_not_a_cycle_and_cycle_is_explicit() {
        let db = Database::open_in_memory().unwrap();
        let root = person(&db, "Root", Sex::Unknown);
        let father = person(&db, "Father", Sex::Male);
        let mother = person(&db, "Mother", Sex::Female);
        let shared = person(&db, "SharedAncestor", Sex::Male);
        for (from, to) in [
            (&father, &root),
            (&mother, &root),
            (&shared, &father),
            (&shared, &mother),
        ] {
            link(&db, RelationshipType::ParentChild, from, to);
        }
        let report = ancestor_report(&db, &root, 2).unwrap();
        assert!(report
            .lines()
            .any(|l| l.contains("[4]") && l.contains("SharedAncestor")));
        assert!(report
            .lines()
            .any(|l| l.contains("[6]") && l.contains("SharedAncestor")));
        assert!(!report.contains("Cycle: branch stopped"));
        let malformed =
            Relationship::new(RelationshipType::ParentChild, root.clone(), shared.clone());
        assert!(db.insert_relationship(&malformed).is_err());
        // Inject only the legacy graph edge into the read-side provider.
        // The actual database and its safety triggers remain unchanged.
        for ancestors in [true, false] {
            let mut report = String::new();
            append_lineage_with(&db, &root, 100, ancestors, &mut report, |id| {
                let mut links = db.list_relationships_for_person(id)?;
                if id == &root || id == &shared {
                    links.push(malformed.clone());
                }
                Ok(links)
            })
            .unwrap();
            assert!(report.contains("Cycle: branch stopped"));
        }
    }

    #[test]
    fn deep_numbering_does_not_overflow() {
        let mut number = "1".to_owned();
        for _ in 0..128 {
            number = next_ahnentafel(&number, false);
        }
        assert_eq!(number, "340282366920938463463374607431768211456");
        assert_eq!(next_ahnentafel("999", true), "1999");
    }

    #[test]
    fn family_sheet_retains_competing_vital_dates_and_explicit_partner() {
        let db = Database::open_in_memory().unwrap();
        let root = person(&db, "Root", Sex::Unknown);
        let partner = person(&db, "ExplicitPartner", Sex::Unknown);
        let mut first = Event::new(EventType::Birth, root.clone());
        first.date = Some(EventDate::Exact(
            CivilDate::from_ymd_opt(1900, 1, 1).unwrap(),
        ));
        let mut second = Event::new(EventType::Birth, root.clone());
        second.date = Some(EventDate::Approximate(
            CivilDate::from_ymd_opt(1901, 1, 1).unwrap(),
        ));
        let mut marriage = Event::new(EventType::Marriage, root.clone());
        marriage.partner_id = Some(partner.clone());
        for event in [&first, &second, &marriage] {
            db.insert_event(event).unwrap();
        }
        let source = Source::new("Synthetic parish register");
        db.insert_source(&source).unwrap();
        let mut citation = Citation::new(source.id.clone(), first.id.clone());
        citation.page = Some("folio 17".into());
        citation.notes = Some("Conflicting date retained".into());
        db.insert_citation(&citation).unwrap();
        let report = family_group_sheet(&db, &root).unwrap();
        assert!(report.contains("Synthetic parish register (folio 17)"));
        assert!(report.contains("Conflicting date retained"));
        assert!(report.contains(&citation.id.as_str()));
        assert!(report.contains(&first.date.unwrap().to_string()));
        assert!(report.contains(&second.date.unwrap().to_string()));
        assert!(report.contains(&first.id.as_str()));
        assert!(report.contains(&second.id.as_str()));
        assert!(report.contains("recorded participant: ExplicitPartner"));
        assert!(report.contains(&partner.as_str()));
    }

    #[test]
    fn family_groups_require_recorded_coparent_links_and_preserve_other_roles() {
        let db = Database::open_in_memory().unwrap();
        let root = person(&db, "Root", Sex::Unknown);
        let a = person(&db, "PartnerOne", Sex::Unknown);
        let b = person(&db, "PartnerTwo", Sex::Unknown);
        let shared = person(&db, "SharedChild", Sex::Unknown);
        let unassigned = person(&db, "UnassignedChild", Sex::Unknown);
        let adopted = person(&db, "AdoptedOnly", Sex::Unknown);
        link(&db, RelationshipType::Spouse, &root, &a);
        link(&db, RelationshipType::Spouse, &b, &root);
        link(&db, RelationshipType::ParentChild, &root, &shared);
        link(&db, RelationshipType::ParentChild, &a, &shared);
        link(&db, RelationshipType::ParentChild, &root, &unassigned);
        link(&db, RelationshipType::AdoptiveParent, &root, &adopted);
        let report = family_group_sheet(&db, &root).unwrap();
        let one = report.find("PartnerOne").unwrap();
        let two = report.find("PartnerTwo").unwrap();
        let ungrouped = report.find("Biological children not assigned").unwrap();
        assert!(one < two && two < ungrouped);
        assert!(report[one..two].contains("SharedChild"));
        assert!(!report[two..ungrouped].contains("SharedChild"));
        assert!(report[ungrouped..].contains("UnassignedChild"));
        assert!(report[report.find("Adopted child:").unwrap()..].contains("AdoptedOnly"));
        assert_eq!(report.matches("SharedChild").count(), 1);
    }
}
