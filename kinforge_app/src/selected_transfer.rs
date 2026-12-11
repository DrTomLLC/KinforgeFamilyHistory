//! Reviewed, additive transfer into a distinct existing local library.
use super::*;
use kinforge_import_export::json::{
    AdditiveMergeStats, PortableArchive, SelectedArchive, SelectionReport,
};
use same_file::Handle;

/// Owns the exact selected snapshot and the destination inspection connection.
/// Dropping this value cancels the operation; no records are written on prepare.
pub struct PreparedSelectedTransfer {
    destination: Application,
    identity: Handle,
    reviewed_token: (u64, i64),
    archive: PortableArchive,
    report: SelectionReport,
    reconciliation: AdditiveMergeStats,
}

/// Successful commit receipt. No recovery point is necessary for a no-op.
#[derive(Debug)]
pub struct SelectedTransferReceipt {
    pub stats: AdditiveMergeStats,
    pub destination: std::path::PathBuf,
    pub recovery_point: Option<std::path::PathBuf>,
}

fn stale() -> KinforgeError {
    KinforgeError::Validation("Destination changed after review; prepare the transfer again".into())
}

impl Application {
    /// Review exact person IDs against a distinct existing destination.
    /// The source snapshot is retained so subsequent source edits cannot
    /// silently change the records that were reviewed.
    pub fn prepare_selected_transfer(
        &self,
        selected: &[PersonId],
        destination: &Path,
    ) -> KinforgeResult<PreparedSelectedTransfer> {
        let mut config = self.config.clone();
        config.database_path = destination.canonicalize()?;
        let identity = Handle::from_path(&config.database_path)?;
        if self.db.is_file_backed() && Handle::from_path(&self.config.database_path)? == identity {
            return Err(KinforgeError::Validation(
                "Choose a different destination library".into(),
            ));
        }
        let destination = Application::open_existing_read_only(config)?;
        let reviewed_token = destination.db.change_token()?;
        let selection = SelectedArchive::snapshot(&self.db, selected)?;
        let report = selection.report().clone();
        let mut archive = selection.into_archive();
        let reconciliation = archive.preview_additive(&destination.db)?;
        if destination.db.change_token()? != reviewed_token
            || Handle::from_path(&destination.config.database_path)? != identity
        {
            return Err(stale());
        }
        Ok(PreparedSelectedTransfer {
            destination,
            identity,
            reviewed_token,
            archive,
            report,
            reconciliation,
        })
    }
}

impl PreparedSelectedTransfer {
    pub fn destination_path(&self) -> &Path {
        &self.destination.config.database_path
    }

    pub fn people(&self) -> &[Person] {
        self.archive.people()
    }

    pub fn report(&self) -> &SelectionReport {
        &self.report
    }

    pub fn reconciliation(&self) -> &AdditiveMergeStats {
        &self.reconciliation
    }

    /// Explicitly consume the reviewed transfer. Reserve the destination
    /// writer before checking freshness and capturing the recovery preimage.
    /// Any failure rolls back the entire additive operation.
    pub fn apply(self) -> KinforgeResult<AdditiveMergeStats> {
        self.apply_with_receipt().map(|receipt| receipt.stats)
    }

    pub fn apply_with_receipt(self) -> KinforgeResult<SelectedTransferReceipt> {
        let Self {
            destination,
            identity,
            reviewed_token,
            mut archive,
            reconciliation,
            ..
        } = self;
        let check = || -> KinforgeResult<()> {
            if Handle::from_path(&destination.config.database_path)? != identity
                || destination.db.change_token()? != reviewed_token
            {
                return Err(stale());
            }
            Ok(())
        };
        check()?;
        let writer = Application::open_existing_desktop(destination.config.clone())?;
        writer.db.write_reserved(|| {
            check()?;
            if archive.preview_additive(&writer.db)? != reconciliation {
                return Err(stale());
            }
            if reconciliation.inserted == 0 {
                return Ok(SelectedTransferReceipt {
                    stats: reconciliation,
                    destination: writer.config.database_path.clone(),
                    recovery_point: None,
                });
            }
            let recovery_point = kinforge_storage::recovery::capture(
                &writer.config.database_path,
                &writer.recovery_directory()?,
            )?;
            check()?;
            let result = archive.merge_additive(&writer.db)?;
            if result != reconciliation {
                return Err(stale());
            }
            Ok(SelectedTransferReceipt {
                stats: result,
                destination: writer.config.database_path.clone(),
                recovery_point: Some(recovery_point),
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            let dir =
                std::env::temp_dir().join(format!("kf-selected-transfer-{}", PersonId::new()));
            std::fs::create_dir(&dir).unwrap();
            Self(dir)
        }
        fn library(&self, name: &str) -> Application {
            Application::open(Config {
                database_path: self.0.join(name),
                backup_on_open: false,
                ..Config::default()
            })
            .unwrap()
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn reviewed_transfer_rejects_alias_and_stale_destination_then_recovers_preimage() {
        let f = Fixture::new();
        let source = f.library("source.db");
        let destination = f.library("destination.db");
        let selected = Person::new(Sex::Female);
        let existing = Person::new(Sex::Male);
        source.db.insert_person(&selected).unwrap();
        destination.db.insert_person(&existing).unwrap();
        let path = destination.config.database_path.clone();
        assert!(source
            .prepare_selected_transfer(
                std::slice::from_ref(&selected.id),
                &source.config.database_path
            )
            .is_err());
        let missing = f.0.join("missing.db");
        assert!(source
            .prepare_selected_transfer(std::slice::from_ref(&selected.id), &missing)
            .is_err());
        assert!(!missing.exists());
        let before = source
            .prepare_selected_transfer(std::slice::from_ref(&selected.id), &path)
            .unwrap();
        assert_eq!(before.reconciliation().inserted, 1);
        assert_eq!(
            destination.db.list_people().unwrap(),
            vec![existing.clone()]
        );
        let unrelated = Person::new(Sex::Unknown);
        destination.db.insert_person(&unrelated).unwrap();
        assert!(before.apply().is_err());
        assert_eq!(destination.db.list_people().unwrap().len(), 2);
        let blocked = source
            .prepare_selected_transfer(std::slice::from_ref(&selected.id), &path)
            .unwrap();
        let recovery = destination.recovery_directory().unwrap();
        std::fs::create_dir_all(recovery.parent().unwrap()).unwrap();
        std::fs::write(&recovery, b"not a recovery directory").unwrap();
        assert!(blocked.apply().is_err());
        assert!(destination.db.get_person(&selected.id).is_err());
        assert_eq!(
            std::fs::read(&recovery).unwrap(),
            b"not a recovery directory"
        );
        std::fs::remove_file(&recovery).unwrap();
        let review = source
            .prepare_selected_transfer(std::slice::from_ref(&selected.id), &path)
            .unwrap();
        let mut revised = selected.clone();
        revised.notes = Some("Later source edit".into());
        source.db.update_person(&revised).unwrap();
        assert_eq!(review.apply().unwrap().inserted, 1);
        assert_eq!(destination.db.get_person(&selected.id).unwrap(), selected);
        assert_eq!(destination.db.get_person(&existing.id).unwrap(), existing);
        assert_eq!(source.db.get_person(&selected.id).unwrap(), revised);
        let usage = destination.recovery_details().unwrap();
        let restored = f.0.join("restored.db");
        kinforge_storage::recovery::restore(&usage.points[0].path, &restored).unwrap();
        let restored = Database::open_existing_current(&restored).unwrap();
        assert_eq!(restored.get_person(&existing.id).unwrap(), existing);
        assert_eq!(restored.get_person(&unrelated.id).unwrap(), unrelated);
        assert!(restored.get_person(&selected.id).is_err());
        assert_eq!(usage.points.len(), 1);
        assert!(source
            .prepare_selected_transfer(&[selected.id], &path)
            .is_err());
    }
}
