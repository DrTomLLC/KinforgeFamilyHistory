# Kinforge Family History

Local-first genealogy software for source-based research and durable historical records.

## Implemented workflows

- Native Windows desktop and command-line applications; twelve Rust workspace crates.
- People and alternate names, events, relationships, places, sources, citations, and research tasks.
- Independent competing claims: separate source, information, and evidence classification; diplomatic transcriptions; documented assessments. Claims never automatically change the family tree.
- Biological ancestry-cycle prevention on new relationship writes; transactional merges and imports.
- Original date wording retained, with precision-aware year searches for recognized Gregorian expressions.
- Managed original documents and photos, with SHA-256 verification, SQLite backup/restore, portable archives and additive snapshot transfer.
- WAL-consistent verified backups, changed-data desktop automatic backups, optional independent backup directory, explicit non-overwriting restores.

## Build and test

```sh
cargo test --locked --workspace
cargo build --release --locked -p kinforge_cli -p kinforge_ui_desktop
```

Windows executables are in `target/release`. Keep the live SQLite database on local disk, not on a network share. Use a secondary backup directory for NAS copies.

## Desktop

Launch `kinforge-desktop` to select or create a database. Open an existing database directly:

```text
kinforge-desktop --db path/to/family.db --tab evidence
kinforge-desktop --db path/to/family.db --config path/to/config.toml
```

The default config on Windows is `%APPDATA%/Kinforge/config.toml`; the default live database is in `%LOCALAPPDATA%/Kinforge`. A malformed existing config fails closed. The CLI and desktop use the same configuration.

Example configuration (adjust paths to your system):

```toml
database_path = "family.db"
backup_on_open = true
max_backups = 10
automatic_backup_minutes = 15
backup_on_close = true
log_level = "warn"
# secondary_backup_dir = "/path/to/independent/backup/location"
```

### Editing backup settings

Open Settings → Edit backup settings to change startup backups, changed-data backups on close, periodic interval (zero disables periodic backups), ordinary retention, and an optional secondary destination. Changes are saved atomically and applied without restarting or changing the opened database. Existing unrelated configuration and the configured default database path are preserved even when a different database is open. Reload if another process changed the configuration. Cancel discards unsaved edits. Reducing backup protection requires explicit confirmation. A secondary path must be absolute and outside the local backup/recovery tree; the worker checks namespaced write/readback/locking before saving. The probe is not a full backup or guarantee of future NAS availability. A change of destination or retention queues a fresh verified backup; existing destination copies are not removed when switching. Protected recovery history is not subject to ordinary retention.

### Desktop backup behavior

Startup backups of an existing compatible database, scheduled changed-data backups, manual ordinary backups, and manual backup/restore copies run on a dedicated worker with a separate SQLite connection. The desktop remains usable while the copy and checksum verification run. Only one desktop backup or restore job is allowed at a time. A successful worker result acknowledges the database change token captured before the copy; later edits remain eligible for another backup. A required close-time backup holds the window open without accepting more edits until the active copy finishes and the change token is checked again. On failure, retry, keep working, or explicitly close without a new backup. A normal backup is not acknowledged until any configured independent copy succeeds.

Pre-migration and pre-destructive-operation recovery snapshots remain mandatory synchronous barriers. They are not waived by background backup success. Network filesystem operations may take longer than SQLite's copy-step deadline; the UI remains responsive while the worker runs. Ordinary retention excludes the protected recovery directory.

### Protected recovery history

Before a destructive or overwriting application operation, Kinforge reserves the SQLite writer, verifies a committed preimage, publishes a recovery point, then commits the mutation. Failure to capture prevents the operation. Recovery points (.kfr) reference SHA-256-addressed 64 KiB blocks in the adjacent `chunks` directory. Unchanged blocks are stored once across points. Old standalone .db recovery snapshots remain readable and untouched. The manifest and its chunk directory must travel together; restore with Kinforge to a NEW standalone .db before sharing or opening a recovered database. Use `kinforge backup recovery` to list points and logical/stored file lengths, and `kinforge backup restore POINT NEW_DB` to verify and recover. The Settings view also lists points and supports background restoration. `kinforge backup recovery-gc` explicitly removes only verified unreferenced blocks after validating all manifests; no history is pruned automatically. Recovery capture still requires a temporary full SQLite snapshot and holds a synchronous writer barrier, so storage savings are persistent, not a promise of constant-time edits. Ordinary independent NAS backups remain standalone and separate from local protected history.

## Evidence and originals

Use the Evidence view or `kinforge claim --help` to record competing claims without fabricating relationships. Original media is preserved in the database; older external path references remain external unless explicitly imported. Managed files currently have a 32 MiB per-file limit; portable JSON/sync has a 128 MiB aggregate original-file limit. Native SQLite snapshots preserve larger total collections.

The desktop Media tab manages preserved originals and external references. Open it directly, or use Manage person/source media or an event's Media action for a scoped library. Create records with historical dates and descriptions, paste or drop an original path, and explicitly save. Attach one original to multiple people, events or sources without duplicating its bytes. Verify the original checksum, inspect bounded PNG/text previews, or extract any supported original to a new file for an external viewer. Metadata edits reject stale records; attachment removal keeps the original, and confirmed deletion requires protected recovery. No external file is modified or deleted. PNG and JPEG images, bounded UTF-8 text, and multipage PDFs on Windows have native previews. Other formats are preserved as exact bytes and can be extracted. Original document bytes are never changed by preview rotation or evidence editing.

Use `kinforge media preserve --help` and `kinforge media extract --help` for verified byte preservation and retrieval.

### Review duplicate people

In People, select the identity to retain and choose Review duplicate merge. Exact normalized complete-name matches are suggestions only; turn off the suggestion filter to choose any other person. Compare both records, including dated events, citations, relationships, independent claims, tasks and attachments. Reverse keep/remove if needed. Confirm only after establishing that the records represent the same individual. An intervening database change invalidates the review. Conflicting known sex, direct relationships and biological ancestor/descendant merges are blocked. Conflicting events and independent claims are retained rather than resolved automatically. Overlapping relationship and attachment identities are preserved; shared media bytes are not copied. A file-backed merge requires a verified protected recovery point before any mutation and reports its location. Restore into a separate database to inspect or recover the pre-merge identities.

## Data interchange

Native SQLite snapshots are the primary complete recovery format. JSON archives include managed originals and independent claims. Sync is explicit, additive, immutable snapshot exchange, not automatic multi-writer replication. Divergent records are rejected atomically. GEDCOM is an interchange format, not a complete backup: do not rely on it to preserve every Kinforge-specific evidence, media, task or relationship attribute.

## Qualification

This is an actively developed application. Do not infer that all production gates are satisfied from a successful compile. Use release-specific test and acceptance records. Keep independent backups of irreplaceable originals and do not use destructive tests on real genealogy records.

### Production release verification

Build and qualify on the owner-approved server-local build host. Publish only actual tested executables or packages, accompanied by their SHA-256 hashes, the source commit, locked-build and test results, native installation and runtime acceptance results, and independent backup/restore evidence. Never publish sample artifacts or provenance generated for placeholder files as evidence of a Kinforge release. No GitHub-hosted build is required. Until all mandatory SPDE gates in [AGENTS.md](AGENTS.md) pass for that exact release, its production status remains unqualified.

## License

MIT OR Apache-2.0.


### Reviewed archival folder imports

In the Media Library, open Reviewed folder import, enter an absolute source-folder path, scan, and select the originals to preserve. Save review as a new JSON file outside the repository, then Load review to resume without hashing the entire collection again. CLI equivalents:

    kinforge --db RESEARCH.db media scan-folder ABSOLUTE_FOLDER NEW_REVIEW.kf-review.json
    kinforge --db RESEARCH.db media import-reviewed REVIEW.kf-review.json

Review manifests initially select nothing. Select only reviewed entries in the desktop or set their selected fields to true in the local manifest before CLI import. Each batch is limited to 128 files / 128 MiB; each scan to 10,000 directory entries / 2 GiB. Explicit source association is optional, not inferred from filenames or manifests. Changed bytes and duplicate hashes are rejected or skipped; individual successes remain committed and failed entries can be retried. Existing originals and manifests are not overwritten. Use SQLite snapshots for full recovery above the portable JSON size limit. Never commit private manifests or source data to Git.
