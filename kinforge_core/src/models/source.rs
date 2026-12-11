use serde::{Deserialize, Serialize};

use super::ids::{RepositoryId, SourceId};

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
    pub notes: Option<String>,
}

impl Source {
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            id: SourceId::new(),
            title: title.into(),
            author: None,
            publication: None,
            year: None,
            repository: None,
            repository_id: None,
            notes: None,
        }
    }
}
