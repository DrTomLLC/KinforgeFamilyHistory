//! Reviewed, append-only updates to verbatim repository descriptions.
use super::*;

pub struct RepositoryAdditionReview {
    sources: Vec<Source>,
    proposed: String,
}

impl RepositoryAdditionReview {
    pub fn sources(&self) -> &[Source] {
        &self.sources
    }
    pub fn proposed(&self) -> &str {
        &self.proposed
    }
}

fn sort_sources(sources: &mut [Source]) {
    sources.sort_by_key(|a| a.id.as_str());
}

impl Application {
    fn check_repository_group(&self, sources: &[Source]) -> KinforgeResult<()> {
        let first = sources
            .first()
            .ok_or_else(|| KinforgeError::Validation("No sources selected".into()))?;
        if sources.iter().any(|s| s.repository != first.repository) {
            return Err(KinforgeError::Validation(
                "Select one exact repository description group".into(),
            ));
        }
        let mut current: Vec<_> = self
            .db
            .list_sources()?
            .into_iter()
            .filter(|s| s.repository == first.repository)
            .collect();
        sort_sources(&mut current);
        if current != sources {
            return Err(KinforgeError::Validation(
                "Repository group membership or source records changed; reopen and review".into(),
            ));
        }
        Ok(())
    }

    /// The caller supplies the entire explicitly reviewed description group.
    /// No name matching, inferred identity, or replacement of prior wording.
    pub fn prepare_repository_addition(
        &self,
        sources: &[Source],
        details: &str,
        provenance: &str,
    ) -> KinforgeResult<RepositoryAdditionReview> {
        if details.trim().is_empty() || provenance.trim().is_empty() {
            return Err(KinforgeError::Validation(
                "Contact details and provenance are required".into(),
            ));
        }
        let mut sources = sources.to_vec();
        sort_sources(&mut sources);
        self.db.atomic(|| {
            self.check_repository_group(&sources)?;
            let original = sources[0].repository.as_deref().unwrap_or("");
            let addition = format!(
                "[Sourced repository contact addition]\n{details}\nProvenance: {provenance}"
            );
            if original.contains(&addition) {
                return Err(KinforgeError::Validation(
                    "Identical sourced addition already recorded".into(),
                ));
            }
            let proposed = if original.is_empty() {
                addition
            } else {
                format!("{original}\n\n{addition}")
            };
            for source in &sources {
                let mut updated = source.clone();
                updated.repository = Some(proposed.clone());
                validation::validate_source(&updated)?;
            }
            Ok(RepositoryAdditionReview { sources, proposed })
        })
    }

    /// Recheck every source and exact group membership under a reserved writer;
    /// one mandatory recovery point and one atomic mutation, never partial.
    pub fn commit_repository_addition(
        &self,
        review: &RepositoryAdditionReview,
    ) -> KinforgeResult<usize> {
        self.db.write_reserved(|| {
            self.check_repository_group(&review.sources)?;
            self.recovery_snapshot()?;
            for source in &review.sources {
                let mut updated = source.clone();
                updated.repository = Some(review.proposed.clone());
                self.db.update_source(&updated)?;
            }
            Ok(review.sources.len())
        })
    }
}
