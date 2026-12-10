//! User-organized collections of exact person records, not family evidence.
use super::{PersonGroupId, PersonId};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PersonGroup {
    pub id: PersonGroupId,
    pub name: String,
    pub members: Vec<PersonId>,
}
impl PersonGroup {
    /// Reserved collection identity, independent of user-defined names.
    /// Kept in the existing portable group format; no schema migration.
    pub fn bookmarks_id() -> PersonGroupId {
        PersonGroupId(uuid::Uuid::from_u128(
            0x6a7f3d21_9c42_5b81_8d63_4e2ac109f731,
        ))
    }

    pub fn is_bookmarks(&self) -> bool {
        self.id == Self::bookmarks_id()
    }

    pub fn new(name: impl Into<String>) -> Self {
        Self {
            id: PersonGroupId::new(),
            name: name.into(),
            members: Vec::new(),
        }
    }
}
