//! A distinct archival institution/contact record, not an inferred place identity.
use super::RepositoryId;
use crate::{KinforgeError, KinforgeResult};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RepositoryRecord {
    pub id: RepositoryId,
    pub name: String,
    pub street_address: String,
    pub locality: String,
    pub region: String,
    pub postal_code: String,
    pub country: String,
    pub telephone: String,
    pub email: String,
    pub website: String,
    pub provenance: String,
}

impl RepositoryRecord {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            id: RepositoryId::new(),
            name: name.into(),
            street_address: String::new(),
            locality: String::new(),
            region: String::new(),
            postal_code: String::new(),
            country: String::new(),
            telephone: String::new(),
            email: String::new(),
            website: String::new(),
            provenance: String::new(),
        }
    }
    pub fn validate(&self) -> KinforgeResult<()> {
        if self.name.trim().is_empty() || self.provenance.trim().is_empty() {
            return Err(KinforgeError::Validation(
                "Repository name and provenance are required".into(),
            ));
        }
        Ok(())
    }
}
