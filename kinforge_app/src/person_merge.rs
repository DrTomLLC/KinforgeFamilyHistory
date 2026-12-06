//! Reviewed, loss-preserving person consolidation. No automatic identity decisions.
use super::*;
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::Arc,
};

#[derive(Debug)]
pub struct MergeSide {
    pub person: Person,
    pub events: Vec<(Event, Vec<Citation>)>,
    pub relationships: Vec<Relationship>,
    pub tasks: Vec<Task>,
    pub claims: Vec<EvidenceClaim>,
    pub media: Vec<(Media, Vec<MediaLink>)>,
}
#[derive(Debug)]
pub struct MergeReview {
    source_id: PersonId,
    target_id: PersonId,
    session: Arc<()>,
    token: (u64, i64),
    pub source: MergeSide,
    pub target: MergeSide,
    pub merged: Person,
    pub warnings: Vec<String>,
    pub blockers: Vec<String>,
}
#[derive(Debug)]
pub struct MergeResult {
    pub person: Person,
    pub recovery: Option<PathBuf>,
}

fn invalid(s: impl Into<String>) -> KinforgeError {
    KinforgeError::Validation(s.into())
}

fn reachable(edges: &HashMap<PersonId, Vec<PersonId>>, from: &PersonId, to: &PersonId) -> bool {
    let mut seen = HashSet::new();
    let mut todo = vec![from.clone()];
    while let Some(id) = todo.pop() {
        if &id == to {
            return true;
        }
        if seen.insert(id.clone()) {
            if let Some(next) = edges.get(&id) {
                todo.extend(next.iter().cloned());
            }
        }
    }
    false
}
fn normalized_name(n: &PersonName) -> String {
    n.full_name()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

impl Application {
    /// Conservative suggestions only: exact normalized complete name variants.
    /// The operator may also select any other record explicitly.
    pub fn duplicate_person_candidates(&self, id: &PersonId) -> KinforgeResult<Vec<Person>> {
        let p = self.db.get_person(id)?;
        let names: HashSet<_> = p
            .names
            .iter()
            .filter(|n| {
                n.given.as_deref().is_some_and(|s| !s.trim().is_empty())
                    && n.surname.as_deref().is_some_and(|s| !s.trim().is_empty())
            })
            .map(normalized_name)
            .collect();
        Ok(self
            .db
            .list_people()?
            .into_iter()
            .filter(|q| q.id != *id && q.names.iter().any(|n| names.contains(&normalized_name(n))))
            .collect())
    }
    fn merge_side(&self, id: &PersonId) -> KinforgeResult<MergeSide> {
        let person = self.db.get_person(id)?;
        let mut events = Vec::new();
        for e in self.db.list_events_for_person(id)? {
            let citations = self.db.list_citations_for_event(&e.id)?;
            events.push((e, citations));
        }
        let mut media = Vec::new();
        let mut seen = HashSet::new();
        for m in self
            .db
            .list_media_for_entity(&MediaEntityType::Person, &id.as_str())?
        {
            if seen.insert(m.id.clone()) {
                let links = self
                    .db
                    .list_media_links_for_media(&m.id)?
                    .into_iter()
                    .filter(|l| {
                        l.entity_type == MediaEntityType::Person && l.entity_id == id.as_str()
                    })
                    .collect();
                media.push((m, links));
            }
        }
        Ok(MergeSide {
            person,
            events,
            media,
            relationships: self.db.list_relationships_for_person(id)?,
            tasks: self.db.list_tasks_for_person(id)?,
            claims: self
                .db
                .list_claims()?
                .into_iter()
                .filter(|c| c.person_id == *id)
                .collect(),
        })
    }

    pub fn review_person_merge(
        &self,
        source: &PersonId,
        target: &PersonId,
    ) -> KinforgeResult<MergeReview> {
        if source == target {
            return Err(invalid("Cannot merge a person with themselves"));
        }
        let token = self.db.change_token()?;
        let (left, right, relationships) = self.db.atomic(|| {
            Ok((
                self.merge_side(source)?,
                self.merge_side(target)?,
                self.db.list_all_relationships()?,
            ))
        })?;
        if self.db.change_token()? != token {
            return Err(invalid("Records changed during review; retry"));
        }
        let mut merged = right.person.clone();
        let mut blockers = Vec::new();
        let mut warnings = Vec::new();
        if left.person.sex != Sex::Unknown
            && merged.sex != Sex::Unknown
            && left.person.sex != merged.sex
        {
            blockers.push("Conflicting recorded sex. Resolve the evidence before merging.".into());
        }
        if merged.sex == Sex::Unknown {
            merged.sex = left.person.sex.clone();
        }
        for n in &left.person.names {
            if !merged.names.contains(n) {
                merged.names.push(n.clone());
            }
        }
        match (&merged.notes, &left.person.notes) {
            (None, Some(n)) => merged.notes = Some(n.clone()),
            (Some(a), Some(b)) if a != b => {
                merged.notes = Some(format!(
                    "{a}\n\n[Notes from merged person {}]\n{b}",
                    left.person.id
                ))
            }
            _ => {}
        }
        if left
            .relationships
            .iter()
            .any(|r| r.person1_id == *target || r.person2_id == *target)
        {
            blockers.push("The two people have a recorded relationship. Review that relationship before merging.".into());
        }
        let mut edges = HashMap::<PersonId, Vec<PersonId>>::new();
        for r in relationships {
            if r.rel_type == RelationshipType::ParentChild {
                edges.entry(r.person1_id).or_default().push(r.person2_id);
            }
        }
        if reachable(&edges, source, target) || reachable(&edges, target, source) {
            blockers.push(
                "Merging an ancestor and descendant would create a biological ancestry cycle."
                    .into(),
            );
        }
        if left
            .events
            .iter()
            .any(|(e, _)| e.partner_id.is_some() && right.events.iter().any(|(r, _)| r.id == e.id))
        {
            blockers.push("Both records participate in the same joint event; merging would erase a distinct participant.".into());
        }
        for kind in [
            EventType::Birth,
            EventType::Death,
            EventType::Baptism,
            EventType::Christening,
            EventType::AdultChristening,
            EventType::Burial,
        ] {
            if left.events.iter().any(|(e, _)| e.event_type == kind)
                && right.events.iter().any(|(e, _)| e.event_type == kind)
            {
                warnings.push(format!("Both records contain {kind} events. All events and citations will be retained, including conflicting evidence."));
            }
        }
        if left
            .media
            .iter()
            .any(|(m, _)| right.media.iter().any(|(n, _)| m.id == n.id))
        {
            warnings.push("Shared media attachments will retain both link identities; no original bytes are duplicated.".into());
        }
        if left.relationships.iter().any(|a| {
            right.relationships.iter().any(|b| {
                let mut changed = a.clone();
                if changed.person1_id == *source {
                    changed.person1_id = target.clone();
                }
                if changed.person2_id == *source {
                    changed.person2_id = target.clone();
                }
                changed.rel_type == b.rel_type
                    && ((changed.person1_id == b.person1_id && changed.person2_id == b.person2_id)
                        || (changed.person1_id == b.person2_id
                            && changed.person2_id == b.person1_id))
            })
        }) {
            warnings.push("Overlapping relationship records will be retained independently, including their notes.".into());
        }
        if !left.claims.is_empty() || !right.claims.is_empty() {
            warnings.push("Independent evidence claims remain separate; merging does not resolve or promote competing claims.".into());
        }
        Ok(MergeReview {
            source_id: source.clone(),
            target_id: target.clone(),
            session: self.backup_session.clone(),
            token,
            source: left,
            target: right,
            merged,
            warnings,
            blockers,
        })
    }

    /// Review is session-bound and invalidated by any intervening DB change.
    /// Reserve the writer before validating and capturing the exact preimage.
    pub fn commit_person_merge(&self, review: &MergeReview) -> KinforgeResult<MergeResult> {
        if !Arc::ptr_eq(&review.session, &self.backup_session) {
            return Err(invalid("Merge review belongs to another database session"));
        }
        self.db.write_reserved(|| {
            if self.db.change_token()? != review.token {
                return Err(invalid("Database changed since merge review; review again"));
            }
            let fresh = self.review_person_merge(&review.source_id, &review.target_id)?;
            if !fresh.blockers.is_empty() {
                return Err(invalid(fresh.blockers.join(" ")));
            }
            let recovery = if self.db.is_file_backed() {
                Some(kinforge_storage::recovery::capture(
                    &self.config.database_path,
                    &self.recovery_directory()?,
                )?)
            } else {
                None
            };
            let source = &review.source_id;
            let target = &review.target_id;
            self.db.update_person(&fresh.merged)?;
            self.db.reassign_events_to_person(source, target)?;
            self.db.reassign_relationships_to_person(source, target)?;
            self.db.reassign_person_attachments(source, target)?;
            self.db.reassign_claims(source, target)?;
            self.db.delete_person(source)?;
            Ok(MergeResult {
                person: self.db.get_person(target)?,
                recovery,
            })
        })
    }
}
