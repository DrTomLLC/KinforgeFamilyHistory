use serde::{Deserialize, Serialize};

use super::ids::{RepositoryId, SourceId};

/// A holding belongs to one source and one exact repository. Preserve ordered
/// call numbers and their individual media classifications without inference.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RepositoryCallNumber {
    pub number: String,
    pub media_types: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RepositoryHolding {
    pub repository_id: RepositoryId,
    pub call_numbers: Vec<RepositoryCallNumber>,
    pub notes: Option<String>,
}

impl RepositoryHolding {
    pub fn new(repository_id: RepositoryId) -> Self {
        Self {
            repository_id,
            call_numbers: Vec::new(),
            notes: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Source {
    pub id: SourceId,
    pub title: String,
    pub author: Option<String>,
    pub publication: Option<String>,
    pub year: Option<i32>,
    pub repository: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository_id: Option<RepositoryId>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub repository_holdings: Vec<RepositoryHolding>,
    pub notes: Option<String>,
}

impl Source {
    pub fn repository_ids(&self) -> impl Iterator<Item = &RepositoryId> {
        self.repository_id
            .iter()
            .chain(self.repository_holdings.iter().map(|h| &h.repository_id))
    }

    pub fn links_repository(&self, id: &RepositoryId) -> bool {
        self.repository_ids().any(|linked| linked == id)
    }

    /// The old single link remains a compatible representation of the first
    /// holding. New holding lists carry all holdings, including the first.
    pub fn set_repository_holdings(&mut self, holdings: Vec<RepositoryHolding>) {
        self.repository_id = holdings.first().map(|h| h.repository_id.clone());
        self.repository_holdings = holdings;
    }

    pub fn new(title: impl Into<String>) -> Self {
        Self {
            id: SourceId::new(),
            title: title.into(),
            author: None,
            publication: None,
            year: None,
            repository: None,
            repository_id: None,
            repository_holdings: Vec::new(),
            notes: None,
        }
    }
}
