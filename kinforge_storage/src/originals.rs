//! Immutable original research files, stored inside SQLite and verified by SHA-256.
use base64::{engine::general_purpose::STANDARD, Engine};
use kinforge_core::{models::MediaId, KinforgeError, KinforgeResult};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{fs::File, io::Read, path::Path};

// A single immutable original may consume the existing entire portable byte budget.
pub const MAX_ORIGINAL_BYTES: usize = MAX_PORTABLE_ORIGINAL_BYTES as usize;
pub const MAX_PORTABLE_ORIGINAL_BYTES: u64 = 128 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ManagedOriginal {
    pub media_id: MediaId,
    pub filename: String,
    pub sha256: String,
    #[serde(with = "encoded")]
    pub bytes: Vec<u8>,
}

mod encoded {
    use super::*;
    pub fn serialize<S: serde::Serializer>(data: &[u8], serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&STANDARD.encode(data))
    }
    pub fn deserialize<'de, D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Vec<u8>, D::Error> {
        let text = String::deserialize(deserializer)?;
        if text.len() > MAX_ORIGINAL_BYTES.div_ceil(3) * 4 {
            return Err(serde::de::Error::custom(
                "Original exceeds portable file size limit",
            ));
        }
        let data = STANDARD.decode(text).map_err(serde::de::Error::custom)?;
        if data.len() > MAX_ORIGINAL_BYTES {
            return Err(serde::de::Error::custom("Original exceeds file size limit"));
        }
        Ok(data)
    }
}

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

impl ManagedOriginal {
    pub fn new(media_id: MediaId, filename: String, bytes: Vec<u8>) -> KinforgeResult<Self> {
        let sha256 = digest(&bytes);
        let value = Self {
            media_id,
            filename,
            sha256,
            bytes,
        };
        value.verify()?;
        Ok(value)
    }

    pub fn read_file(media_id: MediaId, path: &Path) -> KinforgeResult<Self> {
        let filename = path
            .file_name()
            .and_then(|v| v.to_str())
            .ok_or_else(|| {
                KinforgeError::Validation("File must have a valid UTF-8 filename".into())
            })?
            .to_owned();
        let before = std::fs::metadata(path)?;
        if !before.is_file() || before.len() > MAX_ORIGINAL_BYTES as u64 {
            return Err(KinforgeError::Validation(
                "Original must be a regular file no larger than 128 MiB".into(),
            ));
        }
        let file = File::open(path)?;
        let opened = file.metadata()?;
        if !opened.is_file()
            || opened.len() != before.len()
            || opened.modified()? != before.modified()?
        {
            return Err(KinforgeError::Validation(
                "Original changed before opening".into(),
            ));
        }
        let mut bytes = Vec::with_capacity(before.len() as usize);
        (&file)
            .take(MAX_ORIGINAL_BYTES as u64 + 1)
            .read_to_end(&mut bytes)?;
        let after = file.metadata()?;
        if before.len() != after.len()
            || before.modified()? != after.modified()?
            || bytes.len() as u64 != after.len()
        {
            return Err(KinforgeError::Validation(
                "Original changed while reading; retry with a stable file".into(),
            ));
        }
        Self::new(media_id, filename, bytes)
    }

    pub fn verify(&self) -> KinforgeResult<()> {
        if self.filename.trim().is_empty()
            || self.filename == "."
            || self.filename == ".."
            || self.filename.contains(['/', '\\', '\0', '\r', '\n'])
        {
            return Err(KinforgeError::Validation(
                "Original filename must be a plain filename".into(),
            ));
        }
        if self.bytes.len() > MAX_ORIGINAL_BYTES {
            return Err(KinforgeError::Validation(
                "Original exceeds 128 MiB limit".into(),
            ));
        }
        if self.sha256 != digest(&self.bytes) {
            return Err(KinforgeError::Storage(format!(
                "Original SHA-256 mismatch for media {}",
                self.media_id
            )));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OriginalInfo {
    pub media_id: MediaId,
    pub filename: String,
    pub sha256: String,
    pub size_bytes: u64,
}
