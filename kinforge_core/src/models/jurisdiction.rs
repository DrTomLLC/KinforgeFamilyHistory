use super::*;
use crate::{calendar::CivilDate, KinforgeError, KinforgeResult};
use serde::{Deserialize, Serialize};

/// A sourced assertion about a jurisdiction, not a replacement for the recorded place.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JurisdictionRecord {
    pub id: JurisdictionId,
    pub place_id: PlaceId,
    pub from: CivilDate,
    pub to: CivilDate,
    pub category: String,
    pub name: String,
    pub provenance: String,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DateMatch {
    CoversRecordedBounds,
    OverlapsRecordedBounds,
    ApproximateAnchor,
    UnresolvedDate,
    Outside,
}
impl JurisdictionRecord {
    pub fn validate(&self) -> KinforgeResult<()> {
        if self.from > self.to
            || [&self.category, &self.name, &self.provenance]
                .iter()
                .any(|s| s.trim().is_empty() || s.len() > 16384)
        {
            return Err(KinforgeError::Validation(
                "Jurisdiction needs ordered dates, category, name and source provenance".into(),
            ));
        }
        Ok(())
    }
    /// Even a covering interval is only a source-backed candidate, not a proof of location.
    pub fn date_match(&self, date: Option<&EventDate>) -> DateMatch {
        let Some(date) = date else {
            return DateMatch::UnresolvedDate;
        };
        let approximate = matches!(date, EventDate::Approximate(_))
            || matches!(date,EventDate::Verbatim(t) if ["ABT ","ABOUT ","CAL ","EST "].iter().any(|p|t.trim().to_ascii_uppercase().starts_with(p)));
        if approximate {
            return DateMatch::ApproximateAnchor;
        }
        let Some((lo, hi)) = date.search_bounds() else {
            return DateMatch::UnresolvedDate;
        };
        if lo.is_some_and(|d| d > self.to) || hi.is_some_and(|d| d < self.from) {
            return DateMatch::Outside;
        }
        if lo.is_some_and(|d| d >= self.from) && hi.is_some_and(|d| d <= self.to) {
            DateMatch::CoversRecordedBounds
        } else {
            DateMatch::OverlapsRecordedBounds
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn day(s: &str) -> CivilDate {
        CivilDate::parse_iso(s).unwrap()
    }
    #[test]
    fn event_date_matching_never_promotes_approximation_or_unknown() {
        let r = JurisdictionRecord {
            id: JurisdictionId::new(),
            place_id: PlaceId::new(),
            from: day("1900-07-01"),
            to: day("1981-06-30"),
            category: "Civil".into(),
            name: "Town".into(),
            provenance: "Example source".into(),
        };
        assert!(r.validate().is_ok());
        assert_eq!(
            r.date_match(Some(&EventDate::Exact(day("1900-07-01")))),
            DateMatch::CoversRecordedBounds
        );
        assert_eq!(
            r.date_match(Some(&EventDate::Exact(day("1900-06-30")))),
            DateMatch::Outside
        );
        assert_eq!(
            r.date_match(Some(&EventDate::Verbatim("1900".into()))),
            DateMatch::OverlapsRecordedBounds
        );
        assert_eq!(
            r.date_match(Some(&EventDate::Before(day("1900-07-01")))),
            DateMatch::Outside
        );
        assert_eq!(
            r.date_match(Some(&EventDate::After(day("1980-01-01")))),
            DateMatch::OverlapsRecordedBounds
        );
        assert_eq!(
            r.date_match(Some(&EventDate::Approximate(day("1899-01-01")))),
            DateMatch::ApproximateAnchor
        );
        assert_eq!(
            r.date_match(Some(&EventDate::Verbatim("ABT 1900".into()))),
            DateMatch::ApproximateAnchor
        );
        assert_eq!(
            r.date_match(Some(&EventDate::Verbatim("unreadable".into()))),
            DateMatch::UnresolvedDate
        );
        assert_eq!(r.date_match(None), DateMatch::UnresolvedDate);
    }
}
