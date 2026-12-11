//! Separately sourced locality evidence; no assertion silently replaces recorded facts.
use super::{LocalityAssertionId, PlaceId};
use crate::{calendar::CivilDate, KinforgeError, KinforgeResult};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum LocalityValue {
    Name {
        text: String,
        language: Option<String>,
    },
    Coordinates {
        latitude: f64,
        longitude: f64,
        uncertainty_metres: Option<f64>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LocalityAssertion {
    pub id: LocalityAssertionId,
    pub place_id: PlaceId,
    pub value: LocalityValue,
    /// Inclusive recorded bounds. Missing bounds mean unknown.
    pub from: Option<CivilDate>,
    pub to: Option<CivilDate>,
    pub provenance: String,
    pub notes: Option<String>,
}

/// Coverage of a requested date by the recorded bounds, not proof of identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocalityDateCoverage {
    WithinRecordedBounds,
    UnknownBounds,
    OutsideRecordedBounds,
}

impl LocalityDateCoverage {
    pub fn label(self) -> &'static str {
        match self {
            Self::WithinRecordedBounds => "Within recorded bounds",
            Self::UnknownBounds => "Possible; recorded bounds incomplete",
            Self::OutsideRecordedBounds => "Outside recorded bounds",
        }
    }
}

impl LocalityAssertion {
    /// Missing bounds are unknown, never assumed to be indefinitely valid.
    pub fn date_coverage(&self, date: CivilDate) -> LocalityDateCoverage {
        if self.from.is_some_and(|from| date < from) || self.to.is_some_and(|to| date > to) {
            LocalityDateCoverage::OutsideRecordedBounds
        } else if self.from.is_some() && self.to.is_some() {
            LocalityDateCoverage::WithinRecordedBounds
        } else {
            LocalityDateCoverage::UnknownBounds
        }
    }

    pub fn validate(&self) -> KinforgeResult<()> {
        let valid_text = |s: &str| !s.trim().is_empty() && s.len() <= 16384;
        let valid = match &self.value {
            LocalityValue::Name { text, language } => {
                valid_text(text)
                    && language
                        .as_ref()
                        .is_none_or(|l| valid_text(l) && l.len() <= 128)
            }
            LocalityValue::Coordinates {
                latitude,
                longitude,
                uncertainty_metres,
            } => {
                (-90.0..=90.0).contains(latitude)
                    && (-180.0..=180.0).contains(longitude)
                    && uncertainty_metres.is_none_or(|m| m.is_finite() && m >= 0.0)
            }
        };
        if !valid
            || !valid_text(&self.provenance)
            || self.notes.as_ref().is_some_and(|n| n.len() > 16384)
            || matches!((self.from, self.to), (Some(a), Some(b)) if a > b)
        {
            return Err(KinforgeError::Validation(
                "Locality assertion requires valid recorded values, ordered dates and source provenance".into(),
            ));
        }
        Ok(())
    }

    pub fn same_assertion(&self, other: &Self) -> bool {
        self.place_id == other.place_id
            && self.value == other.value
            && self.from == other.from
            && self.to == other.to
            && self.provenance == other.provenance
            && self.notes == other.notes
    }

    pub fn description(&self) -> String {
        match &self.value {
            LocalityValue::Name { text, language } => format!(
                "Name: {text} | Language: {}",
                language.as_deref().unwrap_or("not recorded")
            ),
            LocalityValue::Coordinates {
                latitude,
                longitude,
                uncertainty_metres,
            } => {
                let precision = uncertainty_metres
                    .map(|m| format!("{m} m"))
                    .unwrap_or_else(|| "not recorded".into());
                format!("Coordinates: {latitude}, {longitude} | Uncertainty: {precision}")
            }
        }
    }

    pub fn recorded_period(&self) -> String {
        format!(
            "{} to {}",
            self.from
                .map(|d| d.to_string())
                .unwrap_or_else(|| "unknown".into()),
            self.to
                .map(|d| d.to_string())
                .unwrap_or_else(|| "unknown".into())
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn date_coverage_never_turns_missing_bounds_into_established_validity() {
        let date = |s| CivilDate::parse_iso(s).unwrap();
        let a = date("1800-01-01");
        let b = date("1850-12-31");
        let before = date("1799-12-31");
        let after = date("1851-01-01");
        use LocalityDateCoverage::*;
        let mut record = LocalityAssertion {
            id: LocalityAssertionId::new(),
            place_id: PlaceId::new(),
            value: LocalityValue::Name {
                text: "Old name".into(),
                language: None,
            },
            from: Some(a),
            to: Some(b),
            provenance: "Synthetic register".into(),
            notes: None,
        };
        assert_eq!(record.date_coverage(a), WithinRecordedBounds);
        assert_eq!(record.date_coverage(b), WithinRecordedBounds);
        assert_eq!(record.date_coverage(before), OutsideRecordedBounds);
        assert_eq!(record.date_coverage(after), OutsideRecordedBounds);
        record.to = None;
        assert_eq!(record.date_coverage(a), UnknownBounds);
        assert_eq!(record.date_coverage(after), UnknownBounds);
        assert_eq!(record.date_coverage(before), OutsideRecordedBounds);
        record.from = None;
        assert_eq!(record.date_coverage(before), UnknownBounds);
        record.to = Some(b);
        assert_eq!(record.date_coverage(before), UnknownBounds);
        assert_eq!(record.date_coverage(after), OutsideRecordedBounds);
    }
}
