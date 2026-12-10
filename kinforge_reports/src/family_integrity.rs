//! Read-only, exact-record family integrity review. Findings are research
//! prompts, not automated corrections or determinations of parentage.
use kinforge_core::{models::*, KinforgeResult};
use kinforge_storage::Database;
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum FamilyIssueKind {
    DuplicateRelationship,
    AmbiguousBiologicalParents,
    BiologicalCycle,
    DisconnectedPerson,
    ConflictingExactBirthDates,
    ConflictingExactDeathDates,
    DeathBeforeBirth,
    ParentBornAfterChild,
}

impl FamilyIssueKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::DuplicateRelationship => "Duplicate relationship records",
            Self::AmbiguousBiologicalParents => "Ambiguous biological parent slots",
            Self::BiologicalCycle => "Biological ancestry cycle",
            Self::DisconnectedPerson => "No recorded relationships",
            Self::ConflictingExactBirthDates => "Conflicting exact birth dates",
            Self::ConflictingExactDeathDates => "Conflicting exact death dates",
            Self::DeathBeforeBirth => "Recorded death before recorded birth",
            Self::ParentBornAfterChild => "Recorded parent birth after child birth",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FamilyIssue {
    pub kind: FamilyIssueKind,
    pub people: Vec<PersonId>,
    pub relationships: Vec<RelationshipId>,
    pub events: Vec<EventId>,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FamilyReview {
    pub people_checked: usize,
    pub relationships_checked: usize,
    pub events_checked: usize,
    pub issues: Vec<FamilyIssue>,
}

type ExactDates = Vec<(kinforge_core::calendar::CivilDate, EventId)>;

fn issue(
    kind: FamilyIssueKind,
    people: Vec<PersonId>,
    relationships: Vec<RelationshipId>,
    events: Vec<EventId>,
    detail: String,
) -> FamilyIssue {
    FamilyIssue {
        kind,
        people,
        relationships,
        events,
        detail,
    }
}

/// Iterative Kosaraju traversal. Report exactly the strongly connected
/// components containing cycles, not unrelated descendants of those cycles.
fn cyclic_components(graph: &[Vec<usize>], reverse: &[Vec<usize>]) -> Vec<Vec<usize>> {
    let mut seen = vec![false; graph.len()];
    let mut order = Vec::with_capacity(graph.len());
    for start in 0..graph.len() {
        let mut stack = vec![(start, false)];
        while let Some((node, leaving)) = stack.pop() {
            if leaving {
                order.push(node);
            } else if !seen[node] {
                seen[node] = true;
                stack.push((node, true));
                stack.extend(graph[node].iter().rev().map(|&next| (next, false)));
            }
        }
    }
    seen.fill(false);
    let mut result = Vec::new();
    for start in order.into_iter().rev() {
        if seen[start] {
            continue;
        }
        let mut stack = vec![start];
        let mut component = Vec::new();
        while let Some(node) = stack.pop() {
            if seen[node] {
                continue;
            }
            seen[node] = true;
            component.push(node);
            stack.extend(reverse[node].iter().copied());
        }
        if component.len() > 1 || graph[start].contains(&start) {
            component.sort_unstable();
            result.push(component);
        }
    }
    result
}

/// Capture all inputs under the same SQLite read transaction. Report only
/// explicitly recorded relationships and exact dates. Approximate, ranged,
/// missing and verbatim dates are deliberately not treated as exact.
pub fn review_family_integrity(db: &Database) -> KinforgeResult<FamilyReview> {
    db.atomic(|| {
        let mut people = db.list_people()?;
        people.sort_by_key(|person| person.id.as_str());
        let links = db.list_all_relationships()?;
        let events = db.list_all_events()?;
        let index: HashMap<_, _> = people.iter().enumerate()
            .map(|(i, p)| (p.id.clone(), i)).collect();
        let mut issues = Vec::new();
        let mut graph = vec![Vec::new(); people.len()];
        let mut reverse = vec![Vec::new(); people.len()];
        let mut connected = vec![false; people.len()];
        let mut parent_links = vec![Vec::new(); people.len()];
        let mut biological_records: HashMap<(usize, usize), Vec<RelationshipId>> = HashMap::new();
        let mut duplicates: BTreeMap<(String, usize, usize), Vec<RelationshipId>> = BTreeMap::new();
        for rel in &links {
            let a = *index.get(&rel.person1_id).ok_or_else(|| {
                kinforge_core::KinforgeError::Storage(format!("Missing relationship endpoint {}", rel.person1_id))
            })?;
            let b = *index.get(&rel.person2_id).ok_or_else(|| {
                kinforge_core::KinforgeError::Storage(format!("Missing relationship endpoint {}", rel.person2_id))
            })?;
            connected[a] = true;
            connected[b] = true;
            let symmetric = matches!(
                rel.rel_type,
                RelationshipType::Spouse | RelationshipType::Sibling | RelationshipType::HalfSibling
            );
            let (first, second) = if symmetric && b < a { (b, a) } else { (a, b) };
            duplicates.entry((rel.rel_type.to_string(), first, second))
                .or_default().push(rel.id.clone());
            if rel.rel_type == RelationshipType::ParentChild {
                graph[a].push(b);
                reverse[b].push(a);
                parent_links[b].push(rel.id.clone());
                biological_records.entry((a, b)).or_default().push(rel.id.clone());
            }
        }
        for ((kind, a, b), ids) in duplicates {
            if ids.len() > 1 {
                issues.push(issue(
                    FamilyIssueKind::DuplicateRelationship,
                    vec![people[a].id.clone(), people[b].id.clone()],
                    ids, vec![],
                    format!("{kind}: review separately recorded links and their evidence; do not delete automatically."),
                ));
            }
        }
        for edges in graph.iter_mut().chain(reverse.iter_mut()) {
            edges.sort_unstable();
            edges.dedup();
        }
        for (i, p) in people.iter().enumerate() {
            if !connected[i] {
                issues.push(issue(FamilyIssueKind::DisconnectedPerson, vec![p.id.clone()],
                    vec![], vec![], "May be intentional or require further research.".into()));
            }
            let parents = &reverse[i];
            let males = parents.iter().filter(|&&p| people[p].sex == Sex::Male).count();
            let females = parents.iter().filter(|&&p| people[p].sex == Sex::Female).count();
            if parents.len() > 2 || males > 1 || females > 1 {
                let mut ids = vec![p.id.clone()];
                ids.extend(parents.iter().map(|&p| people[p].id.clone()));
                issues.push(issue(FamilyIssueKind::AmbiguousBiologicalParents, ids,
                    parent_links[i].clone(), vec![],
                    format!("{} distinct recorded biological parents; review conflicting parent slots, not a proof conclusion.", parents.len())));
            }
        }
        for component in cyclic_components(&graph, &reverse) {
            let members: HashSet<_> = component.iter().copied().collect();
            let mut ids = Vec::new();
            for &from in &component {
                for &to in &graph[from] {
                    if members.contains(&to) {
                        ids.extend(biological_records[&(from, to)].iter().cloned());
                    }
                }
            }
            issues.push(issue(FamilyIssueKind::BiologicalCycle,
                component.iter().map(|&i| people[i].id.clone()).collect(), ids, vec![],
                "Recorded biological links form a closed ancestry path; review every listed relationship.".into()));
        }
        let mut births: Vec<ExactDates> = vec![vec![]; people.len()];
        let mut deaths: Vec<ExactDates> = vec![vec![]; people.len()];
        for event in &events {
            let Some(EventDate::Exact(date)) = event.date.as_ref() else { continue; };
            let i = *index.get(&event.person_id).ok_or_else(|| {
                kinforge_core::KinforgeError::Storage(format!("Missing event owner {}", event.person_id))
            })?;
            match event.event_type {
                EventType::Birth => births[i].push((*date, event.id.clone())),
                EventType::Death => deaths[i].push((*date, event.id.clone())),
                _ => {}
            }
        }
        for dates in births.iter_mut().chain(deaths.iter_mut()) {
            dates.sort_by_key(|(date, id)| (*date, id.as_str()));
        }
        for (i, p) in people.iter().enumerate() {
            for (kind, dates) in [
                (FamilyIssueKind::ConflictingExactBirthDates, &births[i]),
                (FamilyIssueKind::ConflictingExactDeathDates, &deaths[i]),
            ] {
                if let (Some(first), Some(last)) = (dates.first(), dates.last()) {
                    if first.0 != last.0 {
                        issues.push(issue(kind, vec![p.id.clone()], vec![],
                            dates.iter().map(|(_, id)| id.clone()).collect(),
                            format!("Recorded exact dates differ ({} to {}); preserve alternatives.", first.0, last.0)));
                    }
                }
            }
            if let (Some((death, did)), Some((birth, bid))) = (deaths[i].first(), births[i].last()) {
                if death < birth {
                    issues.push(issue(FamilyIssueKind::DeathBeforeBirth, vec![p.id.clone()],
                        vec![], vec![did.clone(), bid.clone()],
                        format!("Some recorded exact dates conflict: death {death}, birth {birth}.")));
                }
            }
            for &child in &graph[i] {
                if let (Some((parent_birth, pid)), Some((child_birth, cid))) =
                    (births[i].last(), births[child].first())
                {
                    if parent_birth > child_birth {
                        let relationship_ids = biological_records[&(i, child)].clone();
                        issues.push(issue(FamilyIssueKind::ParentBornAfterChild,
                            vec![p.id.clone(), people[child].id.clone()], relationship_ids,
                            vec![pid.clone(), cid.clone()],
                            format!("Some recorded exact dates conflict: parent {parent_birth}, child {child_birth}.")));
                    }
                }
            }
        }
        for finding in &mut issues {
            finding.relationships.sort_by_key(RelationshipId::as_str);
            finding.events.sort_by_key(EventId::as_str);
        }
        issues.sort_by_cached_key(|finding| (finding.kind, finding.people.iter().map(PersonId::as_str).collect::<Vec<_>>()));
        Ok(FamilyReview {
            people_checked: people.len(),
            relationships_checked: links.len(),
            events_checked: events.len(),
            issues,
        })
    })
}

/// Plain-text report suitable for local CLI output; never modifies records.
pub fn family_integrity_report(db: &Database) -> KinforgeResult<String> {
    let (review, names) = db.atomic(|| {
        let review = review_family_integrity(db)?;
        let names: HashMap<_, _> = db
            .list_people()?
            .into_iter()
            .map(|person| (person.id.clone(), person.display_name()))
            .collect();
        Ok((review, names))
    })?;
    let mut out = format!(
        "Family integrity review\n{} people, {} relationships, {} events checked; {} review findings.\n\
         Findings are research prompts, not automatic corrections. Only exact dates are compared.\n\n",
        review.people_checked, review.relationships_checked, review.events_checked, review.issues.len()
    );
    for finding in review.issues {
        out.push_str(&format!("{}: {}\n", finding.kind.label(), finding.detail));
        for id in finding.people {
            let name = names
                .get(&id)
                .map(String::as_str)
                .unwrap_or("(record unavailable)");
            out.push_str(&format!("  {name} ({id})\n"));
        }
        for id in finding.relationships {
            out.push_str(&format!("  Relationship record: {id}\n"));
        }
        for id in finding.events {
            out.push_str(&format!("  Event record: {id}\n"));
        }
        out.push('\n');
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use kinforge_core::calendar::CivilDate;

    fn person(db: &Database, sex: Sex) -> PersonId {
        let p = Person::new(sex);
        db.insert_person(&p).unwrap();
        p.id
    }
    fn link(db: &Database, kind: RelationshipType, a: &PersonId, b: &PersonId) -> RelationshipId {
        let r = Relationship::new(kind, a.clone(), b.clone());
        db.insert_relationship(&r).unwrap();
        r.id
    }
    fn event(db: &Database, kind: EventType, owner: &PersonId, date: EventDate) -> EventId {
        let mut e = Event::new(kind, owner.clone());
        e.date = Some(date);
        db.insert_event(&e).unwrap();
        e.id
    }

    #[test]
    fn exact_cycle_members_exclude_downstream_descendants() {
        let db = Database::open_in_memory().unwrap();
        let a = person(&db, Sex::Unknown);
        let b = person(&db, Sex::Unknown);
        let c = person(&db, Sex::Unknown);
        let d = person(&db, Sex::Unknown);
        link(&db, RelationshipType::ParentChild, &a, &b);
        assert!(db
            .insert_relationship(&Relationship::new(
                RelationshipType::ParentChild,
                b.clone(),
                a.clone()
            ))
            .is_err());
        link(&db, RelationshipType::ParentChild, &b, &c);
        let review = review_family_integrity(&db).unwrap();
        assert!(!review
            .issues
            .iter()
            .any(|f| f.kind == FamilyIssueKind::BiologicalCycle));
        assert!(review
            .issues
            .iter()
            .any(|f| f.kind == FamilyIssueKind::DisconnectedPerson && f.people == vec![d.clone()]));
        // Synthetic malformed adjacency, independent of protected storage.
        let graph = vec![vec![1], vec![0, 2], vec![], vec![]];
        let reverse = vec![vec![1], vec![0], vec![1], vec![]];
        assert_eq!(cyclic_components(&graph, &reverse), vec![vec![0, 1]]);
    }

    #[test]
    fn duplicate_symmetric_links_and_competing_parents_are_reviewed_not_merged() {
        let db = Database::open_in_memory().unwrap();
        let a = person(&db, Sex::Male);
        let b = person(&db, Sex::Male);
        let c = person(&db, Sex::Unknown);
        let first = link(&db, RelationshipType::Spouse, &a, &b);
        let second = link(&db, RelationshipType::Spouse, &b, &a);
        link(&db, RelationshipType::ParentChild, &a, &c);
        link(&db, RelationshipType::ParentChild, &b, &c);
        let before = db.list_all_relationships().unwrap();
        let review = review_family_integrity(&db).unwrap();
        let duplicate = review
            .issues
            .iter()
            .find(|f| f.kind == FamilyIssueKind::DuplicateRelationship)
            .unwrap();
        assert_eq!(
            duplicate
                .relationships
                .iter()
                .cloned()
                .collect::<HashSet<_>>(),
            HashSet::from([first, second])
        );
        assert!(review
            .issues
            .iter()
            .any(|f| f.kind == FamilyIssueKind::AmbiguousBiologicalParents));
        assert_eq!(db.list_all_relationships().unwrap(), before);
    }

    #[test]
    fn exact_conflicts_retain_events_and_uncertain_dates_do_not_create_false_findings() {
        let db = Database::open_in_memory().unwrap();
        let parent = person(&db, Sex::Unknown);
        let child = person(&db, Sex::Unknown);
        let uncertain = person(&db, Sex::Unknown);
        let date = |year| CivilDate::from_ymd_opt(year, 1, 1).unwrap();
        link(&db, RelationshipType::ParentChild, &parent, &child);
        let parent_birth = event(&db, EventType::Birth, &parent, EventDate::Exact(date(1920)));
        let early_birth = event(&db, EventType::Birth, &child, EventDate::Exact(date(1900)));
        let late_birth = event(&db, EventType::Birth, &child, EventDate::Exact(date(1930)));
        let death = event(&db, EventType::Death, &child, EventDate::Exact(date(1910)));
        event(
            &db,
            EventType::Birth,
            &uncertain,
            EventDate::Approximate(date(2000)),
        );
        event(
            &db,
            EventType::Death,
            &uncertain,
            EventDate::Exact(date(1900)),
        );
        let review = review_family_integrity(&db).unwrap();
        for (kind, expected) in [
            (
                FamilyIssueKind::ConflictingExactBirthDates,
                vec![early_birth.clone(), late_birth.clone()],
            ),
            (FamilyIssueKind::DeathBeforeBirth, vec![death, late_birth]),
            (
                FamilyIssueKind::ParentBornAfterChild,
                vec![parent_birth, early_birth],
            ),
        ] {
            let f = review.issues.iter().find(|f| f.kind == kind).unwrap();
            assert_eq!(
                f.events.iter().cloned().collect::<HashSet<_>>(),
                expected.into_iter().collect()
            );
            assert!(!f.people.contains(&uncertain));
        }
    }
}
