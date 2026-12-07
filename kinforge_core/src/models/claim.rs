//! Independent source-backed assertions. Never promote an assertion into the tree automatically.
use super::{ClaimId, PersonId, SourceId};
use serde::{Deserialize, Serialize};

macro_rules! classification {
    ($name:ident, $default:ident, $($variant:ident),+) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
        pub enum $name { #[default] $default, $($variant),+ }
        impl std::fmt::Display for $name {
            fn fmt(&self,f:&mut std::fmt::Formatter<'_>)->std::fmt::Result { write!(f,"{:?}",self) }
        }
    }
}
classification!(SourceKind, Unknown, Original, Derivative, Authored);
classification!(InformationKind, Unknown, Primary, Secondary);
classification!(EvidenceKind, Unknown, Direct, Indirect, Negative);
classification!(ClaimStatus, Unresolved, Supported, Rejected);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EvidenceClaim {
    pub id: ClaimId,
    pub person_id: PersonId,
    pub source_id: SourceId,
    /// E.g. "Mother", "Birth date", "Birthplace"; claims of the same field can coexist.
    pub field: String,
    pub proposed_value: String,
    pub locator: Option<String>,
    pub transcription: Option<String>,
    /// A separately recorded translation, never a substitute for the source wording.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub translation: Option<String>,
    /// Translator, target language, uncertainties and other translation provenance.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub translation_notes: Option<String>,
    pub source_kind: SourceKind,
    pub information_kind: InformationKind,
    pub evidence_kind: EvidenceKind,
    pub status: ClaimStatus,
    pub rationale: Option<String>,
}

impl EvidenceClaim {
    pub fn new(person_id: PersonId, source_id: SourceId) -> Self {
        Self {
            id: ClaimId::new(),
            person_id,
            source_id,
            field: String::new(),
            proposed_value: String::new(),
            locator: None,
            transcription: None,
            translation: None,
            translation_notes: None,
            source_kind: SourceKind::Unknown,
            information_kind: InformationKind::Unknown,
            evidence_kind: EvidenceKind::Unknown,
            status: ClaimStatus::Unresolved,
            rationale: None,
        }
    }

    pub fn validate(&self) -> crate::KinforgeResult<()> {
        if self.field.trim().is_empty() || self.proposed_value.trim().is_empty() {
            return Err(crate::KinforgeError::Validation(
                "Claim field and proposed value are required".into(),
            ));
        }
        if self.status != ClaimStatus::Unresolved
            && !self
                .rationale
                .as_ref()
                .is_some_and(|s| !s.trim().is_empty())
        {
            return Err(crate::KinforgeError::Validation(
                "Document the reasoning before marking a claim supported or rejected".into(),
            ));
        }
        Ok(())
    }
}
