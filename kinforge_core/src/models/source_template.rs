//! Guided source drafting. Templates never invent evidence or modify an existing source.
use super::Source;
use crate::{KinforgeError, KinforgeResult};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceTemplate {
    Census,
    VitalRegister,
    ChurchRegister,
    Newspaper,
    Military,
    Probate,
    Land,
    Book,
    FamilyBible,
    OralHistory,
    Manuscript,
    WebCollection,
}

impl SourceTemplate {
    pub const ALL: [Self; 12] = [
        Self::Census,
        Self::VitalRegister,
        Self::ChurchRegister,
        Self::Newspaper,
        Self::Military,
        Self::Probate,
        Self::Land,
        Self::Book,
        Self::FamilyBible,
        Self::OralHistory,
        Self::Manuscript,
        Self::WebCollection,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Census => "Census / population schedule",
            Self::VitalRegister => "Civil vital register",
            Self::ChurchRegister => "Church / parish register",
            Self::Newspaper => "Newspaper / periodical",
            Self::Military => "Military / pension file",
            Self::Probate => "Probate / court file",
            Self::Land => "Land / deed register",
            Self::Book => "Published book",
            Self::FamilyBible => "Family Bible",
            Self::OralHistory => "Interview / oral history",
            Self::Manuscript => "Manuscript / private papers",
            Self::WebCollection => "Online collection",
        }
    }
    /// Field guidance, not example data to be saved.
    pub fn guidance(self) -> [&'static str; 4] {
        match self {
            Self::Census => [
                "Official census title and jurisdiction",
                "Enumerating authority",
                "Schedule, series and enumeration year",
                "Archive, collection and catalog reference",
            ],
            Self::VitalRegister => [
                "Register title and locality",
                "Registering authority",
                "Register series, volume and coverage",
                "Custodian or archive",
            ],
            Self::ChurchRegister => [
                "Parish, congregation and register title",
                "Church or record creator",
                "Register series, volume and coverage",
                "Custodian, archive or film catalog",
            ],
            Self::Newspaper => [
                "Publication title",
                "Publisher or editor if known",
                "Edition and issue date",
                "Holding library or digital collection",
            ],
            Self::Military => [
                "Service, pension or military record series",
                "Record-creating authority",
                "Series, file classification and coverage",
                "Archive and catalog",
            ],
            Self::Probate => [
                "Court and probate record series",
                "Court or clerk",
                "Volume, series and coverage",
                "Custodian and catalog",
            ],
            Self::Land => [
                "Land register or deed series",
                "Recording authority",
                "Volume, series and coverage",
                "Custodian and catalog",
            ],
            Self::Book => [
                "Full book title",
                "Author or editor",
                "Edition, publisher and place",
                "Holding library if relevant",
            ],
            Self::FamilyBible => [
                "Bible edition or identified family register",
                "Author or compiler only if known",
                "Imprint, edition and publication details",
                "Document custodian and provenance",
            ],
            Self::OralHistory => [
                "Interview title or identifying description",
                "Interviewee or narrator",
                "Interview date, recording format and interviewer",
                "Custodian or collection",
            ],
            Self::Manuscript => [
                "Collection or manuscript title",
                "Creator or compiler",
                "Series, collection and date range",
                "Holding archive and catalog",
            ],
            Self::WebCollection => [
                "Collection or database title",
                "Responsible publisher or institution",
                "Collection version and access information",
                "Provider and stable collection address",
            ],
        }
    }
    pub fn key(self) -> &'static str {
        match self {
            Self::Census => "census",
            Self::VitalRegister => "vital",
            Self::ChurchRegister => "church",
            Self::Newspaper => "newspaper",
            Self::Military => "military",
            Self::Probate => "probate",
            Self::Land => "land",
            Self::Book => "book",
            Self::FamilyBible => "bible",
            Self::OralHistory => "interview",
            Self::Manuscript => "manuscript",
            Self::WebCollection => "web",
        }
    }
    pub fn parse(value: &str) -> KinforgeResult<Self> {
        Self::ALL
            .into_iter()
            .find(|t| t.key().eq_ignore_ascii_case(value.trim()))
            .ok_or_else(|| KinforgeError::Validation("Unknown source template".into()))
    }
    /// A template changes the editing guidance only. All actual data must
    /// come from reviewed input. Keep template classification out of evidence.
    pub fn draft(self) -> Source {
        Source::new("")
    }
}

/// Create an independent source draft from reviewed bibliographic metadata.
/// Never carry evidence notes, individual citations, or original-file links.
pub fn bibliographic_draft(original: &Source) -> Source {
    let mut draft = Source::new(original.title.clone());
    draft.author = original.author.clone();
    draft.publication = original.publication.clone();
    draft.year = original.year;
    draft.repository = original.repository.clone();
    // Repository identities are local to a library. Require separate review.
    draft
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn templates_are_reusable_without_fabricating_records() {
        for template in SourceTemplate::ALL {
            assert_eq!(SourceTemplate::parse(template.key()).unwrap(), template);
            assert!(template.guidance().iter().all(|s| !s.is_empty()));
            let a = template.draft();
            let b = template.draft();
            assert_ne!(a.id, b.id);
            assert!(a.title.is_empty() && a.notes.is_none() && a.repository_id.is_none());
            assert!(crate::validation::validate_source(&a).is_err());
        }
        assert!(SourceTemplate::parse("unknown").is_err());
    }
    #[test]
    fn bibliographic_copy_has_independent_identity_and_excludes_evidence() {
        let mut original = Source::new("Parish register");
        original.author = Some("Recorded creator".into());
        original.notes = Some("Private transcription".into());
        original.year = Some(1837);
        original.repository_id = Some(super::super::RepositoryId::new());
        original
            .repository_holdings
            .push(super::super::RepositoryHolding::new(
                original.repository_id.clone().unwrap(),
            ));
        let draft = bibliographic_draft(&original);
        assert_ne!(draft.id, original.id);
        assert_eq!(draft.title, original.title);
        assert_eq!(draft.author, original.author);
        assert_eq!(draft.year, original.year);
        assert!(
            draft.notes.is_none()
                && draft.repository_id.is_none()
                && draft.repository_holdings.is_empty()
        );
    }
}
