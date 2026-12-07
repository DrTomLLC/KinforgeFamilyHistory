use super::*;
use crate::{KinforgeError, KinforgeResult};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum HypothesisStatus {
    #[default]
    Open,
    Supported,
    Rejected,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hypothesis {
    pub statement: String,
    pub status: HypothesisStatus,
    pub rationale: String,
    pub supporting: Vec<ClaimId>,
    pub opposing: Vec<ClaimId>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LineageKind {
    DerivedFrom,
    Independent,
    Unresolved,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceLineage {
    pub source: SourceId,
    pub other: SourceId,
    pub kind: LineageKind,
    pub rationale: String,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProofRevision {
    pub recorded_at: String,
    pub change_reason: String,
    pub claims: Vec<EvidenceClaim>,
    pub sources: Vec<Source>,
    pub hypotheses: Vec<Hypothesis>,
    pub lineage: Vec<SourceLineage>,
    /// Researcher-authored documentation of each GPS element, not automatic certification.
    pub search_coverage: String,
    pub citation_review: String,
    pub correlation: String,
    pub conflict_resolution: String,
    pub conclusion: String,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResearchCase {
    pub id: ResearchCaseId,
    pub person_id: PersonId,
    pub question: String,
    pub revisions: Vec<ProofRevision>,
}
fn invalid(msg: &str) -> KinforgeError {
    KinforgeError::Validation(msg.into())
}
pub fn question_key(s: &str) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}
impl ResearchCase {
    pub fn new(person_id: PersonId, question: String) -> Self {
        Self {
            id: ResearchCaseId::new(),
            person_id,
            question,
            revisions: Vec::new(),
        }
    }
    pub fn validate(&self) -> KinforgeResult<()> {
        if self.question.trim().is_empty()
            || self.question.len() > 1024
            || self.revisions.is_empty()
            || self.revisions.len() > 1000
        {
            return Err(invalid(
                "Research case requires a question and 1–1000 revisions",
            ));
        }
        for r in &self.revisions {
            r.validate(&self.person_id, &self.question)?;
        }
        Ok(())
    }
}
impl ProofRevision {
    pub fn new(claims: Vec<EvidenceClaim>, sources: Vec<Source>) -> Self {
        Self {
            recorded_at: crate::calendar::local_task_timestamp(),
            change_reason: String::new(),
            claims,
            sources,
            hypotheses: Vec::new(),
            lineage: Vec::new(),
            search_coverage: String::new(),
            citation_review: String::new(),
            correlation: String::new(),
            conflict_resolution: String::new(),
            conclusion: String::new(),
        }
    }
    pub fn validate(&self, person: &PersonId, question: &str) -> KinforgeResult<()> {
        if self.recorded_at.trim().is_empty()
            || self.change_reason.trim().is_empty()
            || self.claims.len() > 5000
            || self.sources.len() > 5000
            || self.hypotheses.len() > 500
            || self.lineage.len() > 5000
        {
            return Err(invalid(
                "Revision needs a timestamp and change reason and must fit research limits",
            ));
        }
        let source_ids: HashSet<_> = self.sources.iter().map(|s| &s.id).collect();
        let claim_ids: HashSet<_> = self.claims.iter().map(|c| &c.id).collect();
        if source_ids.len() != self.sources.len() || claim_ids.len() != self.claims.len() {
            return Err(invalid("Duplicate snapshot ID"));
        }
        for c in &self.claims {
            c.validate()?;
            if &c.person_id != person
                || question_key(&c.field) != question_key(question)
                || !source_ids.contains(&c.source_id)
            {
                return Err(invalid(
                    "Assertion is outside this question or missing its source snapshot",
                ));
            }
        }
        let mut statements = HashSet::new();
        for h in &self.hypotheses {
            if h.statement.trim().is_empty()
                || !statements.insert(question_key(&h.statement))
                || h.rationale.trim().is_empty()
            {
                return Err(invalid(
                    "Hypotheses require unique statements and reasoning",
                ));
            }
            let mut linked = HashSet::new();
            for id in h.supporting.iter().chain(&h.opposing) {
                if !claim_ids.contains(id) || !linked.insert(id) {
                    return Err(invalid(
                        "Hypothesis has a missing or repeated assertion link",
                    ));
                }
            }
            if h.status == HypothesisStatus::Supported && h.supporting.is_empty()
                || h.status == HypothesisStatus::Rejected && h.opposing.is_empty()
            {
                return Err(invalid("Reviewed hypothesis needs corresponding evidence"));
            }
        }
        let mut pairs = HashSet::new();
        let mut graph: HashMap<&SourceId, Vec<&SourceId>> = HashMap::new();
        for l in &self.lineage {
            let a = l.source.to_string();
            let b = l.other.to_string();
            let pair = if a < b { (a, b) } else { (b, a) };
            if l.source == l.other
                || !source_ids.contains(&l.source)
                || !source_ids.contains(&l.other)
                || !pairs.insert(pair)
                || l.rationale.trim().is_empty()
            {
                return Err(invalid(
                    "Source lineage needs a unique pair, two existing sources and reasoning",
                ));
            }
            if l.kind == LineageKind::DerivedFrom {
                graph.entry(&l.source).or_default().push(&l.other);
            }
        }
        // Iterative traversal avoids recursion on long derivative chains.
        fn ancestors<'a>(
            graph: &HashMap<&'a SourceId, Vec<&'a SourceId>>,
            start: &'a SourceId,
        ) -> HashSet<&'a SourceId> {
            let mut seen = HashSet::new();
            let mut stack: Vec<_> = graph.get(start).into_iter().flatten().copied().collect();
            while let Some(id) = stack.pop() {
                if !seen.insert(id) {
                    continue;
                }
                if let Some(next) = graph.get(id) {
                    stack.extend(next.iter().copied());
                }
            }
            seen
        }
        for l in &self.lineage {
            if l.kind == LineageKind::DerivedFrom && ancestors(&graph, &l.other).contains(&l.source)
            {
                return Err(invalid("Cyclic derivative source lineage"));
            }
            if l.kind == LineageKind::Independent {
                let a = ancestors(&graph, &l.source);
                let b = ancestors(&graph, &l.other);
                if a.contains(&l.other) || b.contains(&l.source) || !a.is_disjoint(&b) {
                    return Err(invalid(
                        "Independence contradicts recorded derivative lineage or shared ancestry",
                    ));
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn derivative_graph_rejects_cycles_duplicate_pairs_and_false_independence() {
        let p = PersonId::new();
        let a = Source::new("Copy A");
        let b = Source::new("Copy B");
        let c = Source::new("Parent");
        let d = Source::new("Another source");
        let mut r = ProofRevision::new(vec![], vec![a.clone(), b.clone(), c.clone(), d.clone()]);
        r.change_reason = "Initial lineage review".into();
        let edge = |source: &Source, other: &Source, kind| SourceLineage {
            source: source.id.clone(),
            other: other.id.clone(),
            kind,
            rationale: "Explicit documented assessment".into(),
        };
        r.lineage = vec![
            edge(&a, &c, LineageKind::DerivedFrom),
            edge(&b, &c, LineageKind::DerivedFrom),
            edge(&a, &d, LineageKind::Independent),
        ];
        assert!(r.validate(&p, "Question").is_ok());
        r.lineage.push(edge(&a, &b, LineageKind::Independent));
        assert!(r.validate(&p, "Question").is_err());
        r.lineage.pop();
        r.lineage.push(edge(&c, &a, LineageKind::DerivedFrom));
        assert!(r.validate(&p, "Question").is_err());
        r.lineage.pop();
        r.lineage.push(edge(&c, &d, LineageKind::DerivedFrom));
        assert!(r.validate(&p, "Question").is_err());
        r.lineage.pop();
        r.lineage.pop();
        r.lineage.push(edge(&c, &d, LineageKind::DerivedFrom));
        r.lineage.push(edge(&d, &a, LineageKind::DerivedFrom));
        assert!(r.validate(&p, "Question").is_err());
    }
    #[test]
    fn hypotheses_require_unique_reasoned_and_valid_assertion_links() {
        let p = PersonId::new();
        let s = Source::new("Record");
        let mut claim = EvidenceClaim::new(p.clone(), s.id.clone());
        claim.field = "Mother".into();
        claim.proposed_value = "A".into();
        let mut r = ProofRevision::new(vec![claim.clone()], vec![s]);
        r.change_reason = "Initial".into();
        let h = Hypothesis {
            statement: "A is mother".into(),
            status: HypothesisStatus::Supported,
            rationale: "Reason".into(),
            supporting: vec![claim.id.clone()],
            opposing: vec![],
        };
        r.hypotheses.push(h.clone());
        assert!(r.validate(&p, "mother").is_ok());
        r.hypotheses.push(h);
        assert!(r.validate(&p, "Mother").is_err());
        r.hypotheses.pop();
        r.hypotheses[0].opposing.push(claim.id.clone());
        assert!(r.validate(&p, "Mother").is_err());
        r.hypotheses[0].opposing.clear();
        r.hypotheses[0].supporting.clear();
        assert!(r.validate(&p, "Mother").is_err());
        r.hypotheses[0].status = HypothesisStatus::Open;
        assert!(r.validate(&p, "Mother").is_ok());
        assert!(r.validate(&PersonId::new(), "Mother").is_err());
    }
}
