pub mod gedcom;
pub mod json;

pub use gedcom::{export_gedcom, import_gedcom};
pub use json::{export_json, import_json};

/// Publish a consistent GEDCOM export to a new path without overwriting data.
pub fn export_gedcom_file(db: &kinforge_storage::Database, path: &std::path::Path) -> kinforge_core::KinforgeResult<()> {
    db.atomic(|| kinforge_storage::backup::publish_new_file(path, |file| {
        export_gedcom(db, &mut std::io::BufWriter::new(file))
    }))
}

/// Publish a consistent JSON export to a new path without overwriting data.
pub fn export_json_file(db: &kinforge_storage::Database, path: &std::path::Path) -> kinforge_core::KinforgeResult<()> {
    db.atomic(|| kinforge_storage::backup::publish_new_file(path, |file| {
        export_json(db, &mut std::io::BufWriter::new(file))
    }))
}

/// Statistics returned after any import operation.
#[derive(Debug, Default)]
pub struct ImportStats {
    pub people: usize,
    pub events: usize,
    pub sources: usize,
    pub relationships: usize,
    pub places: usize,
    pub duplicates_skipped: usize,
}
