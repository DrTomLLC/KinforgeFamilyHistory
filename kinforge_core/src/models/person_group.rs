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
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            id: PersonGroupId::new(),
            name: name.into(),
            members: Vec::new(),
        }
    }
}
