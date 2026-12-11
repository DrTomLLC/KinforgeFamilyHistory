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

impl LocalityAssertion {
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
