//! Bounded, opt-in document-library qualification using synthetic originals.
use kinforge_app::Application;
use kinforge_core::models::*;
use kinforge_storage::{
    originals::{MAX_ORIGINAL_BYTES, MAX_PORTABLE_ORIGINAL_BYTES},
    Database,
};
use std::{
    io::Write,
    path::{Path, PathBuf},
    time::Instant,
};

struct Temp(PathBuf);
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

// Distinct content in every 64 KiB block so recovery cannot pass merely
// because a single repeated block deduplicates the entire fixture.
fn create_fixture(path: &Path, index: u32, size: usize) {
    let mut file = std::fs::File::create(path).unwrap();
    let mut remaining = size;
    let mut block = 0u32;
    let mut data = vec![0u8; 65536];
    while remaining > 0 {
        data.fill((index % 251) as u8);
        data[..4].copy_from_slice(&index.to_le_bytes());
        data[4..8].copy_from_slice(&block.to_le_bytes());
        let n = remaining.min(data.len());
        file.write_all(&data[..n]).unwrap();
        remaining -= n;
        block += 1;
    }
    file.sync_all().unwrap();
}

#[test]
#[ignore = "Large synthetic library qualification: run explicitly; bounded to less than 2 GiB temporary storage"]
fn large_document_library_backup_recovery_and_limits() {
    let dir = Temp(std::env::temp_dir().join(format!("kf-document-library-{}", MediaId::new())));
    std::fs::create_dir(&dir.0).unwrap();
    let start = Instant::now();
    let a = Application::open(kinforge_config::Config {
        database_path: dir.0.join("library.db"),
        backup_on_open: false,
        backup_on_close: false,
        max_backups: 2,
        automatic_backup_minutes: 0,
        secondary_backup_dir: Some(dir.0.join("independent")),
        ..Default::default()
    })
    .unwrap();
    let source = a
        .add_source("Synthetic archive", None, None, None, None, None)
        .unwrap();
    let person = a
        .add_person(Some("Synthetic"), Some("Researcher"), Sex::Unknown, None)
        .unwrap();
    let db = a.database();
    db.atomic(|| {
        for n in 0..1000 {
            db.insert_media(&Media::new(format!("Reference {n}"), MediaType::Document))?;
        }
        Ok(())
    })
    .unwrap();
    let input = dir.0.join("synthetic.bin");
    let mut documents = Vec::new();
    for index in 0..5 {
        let size = if index < 4 {
            MAX_ORIGINAL_BYTES
        } else {
            1024 * 1024
        };
        create_fixture(&input, index, size);
        let media = a
            .import_original(
                &format!("Document {index}"),
                MediaType::Document,
                &input,
                Some((MediaEntityType::Source, source.id.as_str())),
            )
            .unwrap();
        let original = db.get_original(&media.id).unwrap();
        assert_eq!(original.bytes, std::fs::read(&input).unwrap());
        documents.push(media);
        if index == 3 {
            let portable = db.list_portable_originals().unwrap();
            assert_eq!(
                portable.iter().map(|o| o.bytes.len() as u64).sum::<u64>(),
                MAX_PORTABLE_ORIGINAL_BYTES
            );
            drop(portable);
            let archive_start = Instant::now();
            let archive = dir.0.join("at-limit.json");
            let expected = db.list_original_info().unwrap();
            kinforge_import_export::export_json_file(db, &archive).unwrap();
            let portable_path = dir.0.join("portable-restored.db");
            {
                let restored = Database::open(&portable_path).unwrap();
                let mut reader = std::io::BufReader::new(std::fs::File::open(&archive).unwrap());
                kinforge_import_export::import_json(&restored, &mut reader).unwrap();
                assert_eq!(restored.list_original_info().unwrap(), expected);
                assert_eq!(restored.list_media().unwrap().len(), 1004);
                for original in &expected {
                    assert_eq!(
                        restored.get_original(&original.media_id).unwrap().sha256,
                        original.sha256
                    );
                }
            }
            // These two files are exclusively generated for this test; remove
            // after verification before creating the larger backup/recovery set.
            std::fs::remove_file(&archive).unwrap();
            std::fs::remove_file(&portable_path).unwrap();
            println!(
                "Exact 128 MiB portable JSON export/import verified in {:?}",
                archive_start.elapsed()
            );
        }
    }
    let info = db.list_original_info().unwrap();
    assert_eq!(info.len(), 5);
    assert_eq!(
        info.iter().map(|o| o.size_bytes).sum::<u64>(),
        129 * 1024 * 1024
    );
    assert_eq!(db.list_media().unwrap().len(), 1005);
    assert!(db.list_portable_originals().is_err());
    let refused = dir.0.join("over-limit.json");
    assert!(kinforge_import_export::export_json_file(db, &refused).is_err());
    assert!(!refused.exists());
    // A too-large original must not create metadata or an attachment.
    let too_big = dir.0.join("oversize.bin");
    std::fs::File::create(&too_big)
        .unwrap()
        .set_len(MAX_ORIGINAL_BYTES as u64 + 1)
        .unwrap();
    assert!(a
        .import_original(
            "Oversize",
            MediaType::Document,
            &too_big,
            Some((MediaEntityType::Person, person.id.as_str()))
        )
        .is_err());
    assert_eq!(db.list_media().unwrap().len(), 1005);
    assert_eq!(db.list_original_info().unwrap(), info);
    std::fs::remove_file(&too_big).unwrap();
    std::fs::remove_file(&input).unwrap();
    println!(
        "Imported 129 MiB across five originals and 1,000 references in {:?}",
        start.elapsed()
    );

    let backup_start = Instant::now();
    let primary = a.backup_now().unwrap();
    let key = kinforge_storage::backup::backup_namespace(&a.backup_directory().unwrap()).unwrap();
    let secondary = dir
        .0
        .join("independent")
        .join("library.db")
        .join(key)
        .join(primary.file_name().unwrap());
    assert!(secondary.is_file());
    let dest = dir.0.join("restored.db");
    Application::restore_backup_to(&secondary, &dest).unwrap();
    let restored = Database::open(&dest).unwrap();
    assert_eq!(restored.list_original_info().unwrap(), info);
    assert_eq!(restored.list_media().unwrap().len(), 1005);
    assert_eq!(
        restored
            .list_media_for_entity(&MediaEntityType::Source, &source.id.as_str())
            .unwrap()
            .len(),
        5
    );
    for document in &documents {
        assert_eq!(
            restored.get_original(&document.id).unwrap().sha256,
            db.get_original(&document.id).unwrap().sha256
        );
    }
    drop(restored);
    println!(
        "Backup plus independent restore verified in {:?}",
        backup_start.elapsed()
    );

    let recovery_start = Instant::now();
    let deleted = &documents[0];
    let links = db.list_media_links_for_media(&deleted.id).unwrap();
    a.delete_media_checked(deleted, &links, true).unwrap();
    assert!(db.get_original(&deleted.id).is_err());
    let usage = a.recovery_details().unwrap();
    assert_eq!(usage.points.len(), 1);
    let point = &usage.points[0].path;
    let recovered_path = dir.0.join("recovered.db");
    Application::restore_backup_to(point, &recovered_path).unwrap();
    let recovered = Database::open(&recovered_path).unwrap();
    assert_eq!(recovered.list_original_info().unwrap(), info);
    assert_eq!(recovered.list_media().unwrap().len(), 1005);
    assert_eq!(
        recovered.list_media_links_for_media(&deleted.id).unwrap(),
        links
    );
    assert_eq!(
        recovered.get_original(&deleted.id).unwrap().sha256,
        info.iter()
            .find(|o| o.media_id == deleted.id)
            .unwrap()
            .sha256
    );
    for original in &info {
        assert_eq!(
            recovered.get_original(&original.media_id).unwrap().sha256,
            original.sha256
        );
    }
    println!("Recoverable deletion and verified restore in {:?}; recovery stored {} bytes; logical {} bytes",recovery_start.elapsed(),usage.stored_bytes,usage.logical_bytes);
    println!("Phase 07 qualification total {:?}", start.elapsed());
}
