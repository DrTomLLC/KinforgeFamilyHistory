mod person_merge;
mod selected_transfer;
use kinforge_config::{BackupPolicy, Config};
use kinforge_core::{models::*, validation, KinforgeError, KinforgeResult};
use kinforge_plugin_api::{PluginEvent, PluginRegistry};
pub use kinforge_storage::repository::PlaceMergeReview;
use kinforge_storage::{repository::DatabaseStats, Database, FtsPage, FtsResult};
pub use person_merge::{MergeResult, MergeReview, MergeSide};
pub use selected_transfer::{PreparedSelectedTransfer, SelectedTransferReceipt};
mod repository_addition;
pub use repository_addition::RepositoryAdditionReview;
use std::path::Path;
use std::sync::Mutex;
pub mod archive_review;

/// A single issue found during an integrity check.
#[derive(Debug, Clone)]
pub struct IntegrityIssue {
    pub severity: &'static str, // "warning" or "error"
    pub entity_type: String,
    pub id: String,
    pub message: String,
}

/// A single hit from a notes full-text search.
#[derive(Debug, Clone)]
pub struct NotesMatch {
    /// "Person" or "Event"
    pub kind: String,
    /// UUID of the entity
    pub id: String,
    /// Human-readable label (person name, or "Name — EventType")
    pub label: String,
    /// The full notes text that matched
    pub notes: String,
}

/// Metadata about a single backup file.
#[derive(Debug, Clone)]
pub struct BackupInfo {
    pub path: std::path::PathBuf,
    pub size_bytes: u64,
    /// Timestamp string extracted from the filename (e.g. "2026-03-27_14-00-00")
    pub timestamp: String,
}

pub struct Application {
    db: Database,
    pub config: Config,
    plugins: Mutex<PluginRegistry>,
    last_backup_token: Mutex<Option<(u64, i64)>>,
    backup_session: std::sync::Arc<()>,
}

impl Application {
    /// Read-only access to the underlying database.
    ///
    /// Prefer using Application methods directly. This accessor exists for
    /// report and import/export functions that operate at the storage layer.
    pub fn database(&self) -> &Database {
        &self.db
    }

    /// Register a plugin with the application.  Its `on_load` hook is called
    /// immediately.  Registered plugins receive `PluginEvent` notifications
    /// after every significant write operation.
    pub fn register_plugin(
        &self,
        plugin: Box<dyn kinforge_plugin_api::KinforgePlugin>,
    ) -> KinforgeResult<()> {
        self.plugins.lock().unwrap().register(plugin)
    }

    /// Number of currently registered plugins.
    pub fn plugin_count(&self) -> usize {
        self.plugins.lock().unwrap().plugin_count()
    }

    /// Internal: fire an event to all registered plugins.
    fn fire(&self, event: PluginEvent) {
        self.plugins.lock().unwrap().notify(&event);
    }
}

impl Application {
    pub fn open(config: Config) -> KinforgeResult<Self> {
        Self::open_with_backup_policy(config, false)
    }

    /// Desktop schedules ordinary startup backups after opening. Migration
    /// recovery remains a mandatory verified barrier before schema changes.
    pub fn open_desktop(config: Config) -> KinforgeResult<Self> {
        Self::open_with_backup_policy(config, true)
    }

    /// Open a current-schema library for a session switch. No implicit creation,
    /// migration or change to the persisted configuration is permitted here.
    pub fn open_existing_desktop(config: Config) -> KinforgeResult<Self> {
        Self::open_existing_library(config, false)
    }

    /// Open an existing local library for an inspection-only workflow.
    pub fn open_existing_read_only(config: Config) -> KinforgeResult<Self> {
        Self::open_existing_library(config, true)
    }

    fn checked_existing_config(mut config: Config) -> KinforgeResult<Config> {
        config.validate()?;
        config.database_path = std::fs::canonicalize(&config.database_path)?;
        if !config.database_path.is_file() {
            return Err(KinforgeError::Validation(
                "Select an existing local Kinforge database file".into(),
            ));
        }
        #[cfg(windows)]
        if matches!(config.database_path.components().next(), Some(std::path::Component::Prefix(prefix))
            if matches!(prefix.kind(), std::path::Prefix::UNC(..) | std::path::Prefix::VerbatimUNC(..)))
        {
            return Err(KinforgeError::Validation(
                "Live libraries must reside on local storage, not SMB".into(),
            ));
        }
        if config
            .secondary_backup_dir
            .as_ref()
            .and_then(|p| p.canonicalize().ok())
            .is_some_and(|p| config.database_path.starts_with(p))
        {
            return Err(KinforgeError::Validation(
                "Restore the backup to a separate local library before opening it".into(),
            ));
        }
        if kinforge_storage::backup::is_snapshot_name(&config.database_path) {
            return Err(KinforgeError::Validation(
                "Restore the snapshot to a separate local library first".into(),
            ));
        }
        Ok(config)
    }

    fn open_existing_library(config: Config, read_only: bool) -> KinforgeResult<Self> {
        let config = Self::checked_existing_config(config)?;
        let db = if read_only {
            Database::open_existing_read_only(&config.database_path)?
        } else {
            Database::open_existing_current(&config.database_path)?
        };
        Ok(Self {
            db,
            config,
            plugins: Mutex::new(PluginRegistry::new()),
            last_backup_token: Mutex::new(None),
            backup_session: std::sync::Arc::new(()),
        })
    }

    /// Startup may migrate an existing library only behind the verified recovery
    /// barrier. Unlike the general CLI opener, it cannot create a database.
    pub fn open_existing_migrating_desktop(config: Config) -> KinforgeResult<Self> {
        let config = Self::checked_existing_config(config)?;
        let db = Database::open_existing_with_migration_guard(&config.database_path, |_| {
            let dir = backup_dir_for(&config)?.join("recovery");
            kinforge_storage::recovery::capture(&config.database_path, &dir)?;
            create_backup(&config, None, false)?;
            Ok(())
        })?;
        Ok(Self {
            db,
            config,
            plugins: Mutex::new(PluginRegistry::new()),
            last_backup_token: Mutex::new(None),
            backup_session: std::sync::Arc::new(()),
        })
    }

    /// Explicitly create a new empty library using verified, no-overwrite
    /// snapshot publication. Never initialize or replace an existing file.
    pub fn create_new_desktop(mut config: Config) -> KinforgeResult<Self> {
        config.validate()?;
        let path = &config.database_path;
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."))
            .canonicalize()?;
        if !parent.is_dir()
            || path
                .extension()
                .and_then(|x| x.to_str())
                .is_none_or(|x| !x.eq_ignore_ascii_case("db"))
        {
            return Err(KinforgeError::Validation(
                "Choose an existing local folder and a new .db filename".into(),
            ));
        }
        config.database_path = parent.join(
            path.file_name()
                .ok_or_else(|| KinforgeError::Validation("Missing filename".into()))?,
        );
        #[cfg(windows)]
        if matches!(parent.components().next(), Some(std::path::Component::Prefix(prefix))
            if matches!(prefix.kind(), std::path::Prefix::UNC(..) | std::path::Prefix::VerbatimUNC(..)))
        {
            return Err(KinforgeError::Validation(
                "Live libraries must reside on local storage, not SMB".into(),
            ));
        }
        if parent.components().any(|c| {
            c.as_os_str()
                .to_string_lossy()
                .eq_ignore_ascii_case("backups")
        }) || config
            .secondary_backup_dir
            .as_ref()
            .and_then(|p| p.canonicalize().ok())
            .is_some_and(|p| parent.starts_with(p))
            || kinforge_storage::backup::is_snapshot_name(&config.database_path)
        {
            return Err(KinforgeError::Validation(
                "Choose a separate library location outside backup storage".into(),
            ));
        }
        let empty = Database::open_in_memory()?;
        empty.snapshot(&config.database_path)?;
        Self::open_existing_desktop(config)
    }

    fn open_with_backup_policy(mut config: Config, defer_ordinary: bool) -> KinforgeResult<Self> {
        config.validate()?;
        // Ensure the database parent directory exists.
        if let Some(parent) = config.database_path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent).map_err(KinforgeError::Io)?;
            }
        }

        // Resolve aliases before opening/backup scoping. For a new database
        // resolve the parent without creating a second database.
        let path = &config.database_path;
        config.database_path = if path.try_exists()? {
            std::fs::canonicalize(path)?
        } else {
            let parent = path
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(Path::new("."));
            std::fs::canonicalize(parent)?.join(
                path.file_name()
                    .ok_or_else(|| KinforgeError::Validation("Missing database filename".into()))?,
            )
        };
        // Ordinary current-schema startup backups remain optional. The
        // migration recovery barrier instead runs with a reserved writer.
        let existing = config.database_path.try_exists()?;
        if existing
            && !defer_ordinary
            && config.backup_on_open
            && !kinforge_storage::backup::needs_migration(&config.database_path)?
        {
            create_backup(&config, None, false)?;
        }

        let db = Database::open_with_migration_guard(&config.database_path, |version| {
            if existing || version > 0 {
                let dir = backup_dir_for(&config)?.join("recovery");
                // Retain a verified, deduplicated pre-migration recovery point,
                // outside ordinary backup retention.
                kinforge_storage::recovery::capture(&config.database_path, &dir)?;
                create_backup(&config, None, false)?;
            }
            Ok(())
        })?;
        Ok(Self {
            db,
            config,
            plugins: Mutex::new(PluginRegistry::new()),
            last_backup_token: Mutex::new(None),
            backup_session: std::sync::Arc::new(()),
        })
    }

    pub fn open_in_memory() -> KinforgeResult<Self> {
        let db = Database::open_in_memory()?;
        Ok(Self {
            db,
            config: Config::default(),
            plugins: Mutex::new(PluginRegistry::new()),
            last_backup_token: Mutex::new(None),
            backup_session: std::sync::Arc::new(()),
        })
    }

    // ── Statistics ─────────────────────────────────────────────────────────

    pub fn stats(&self) -> KinforgeResult<DatabaseStats> {
        self.db.stats()
    }

    // ── People ─────────────────────────────────────────────────────────────

    pub fn add_person(
        &self,
        given: Option<&str>,
        surname: Option<&str>,
        sex: Sex,
        notes: Option<&str>,
    ) -> KinforgeResult<Person> {
        let mut person = Person::new(sex);
        if given.is_some() || surname.is_some() {
            person.names.push(PersonName {
                given: given.map(|s| s.to_string()),
                surname: surname.map(|s| s.to_string()),
                name_type: NameType::Birth,
                prefix: None,
                suffix: None,
            });
        }
        person.notes = notes.map(|s| s.to_string());
        validation::validate_person(&person)?;
        self.db.insert_person(&person)?;
        self.fire(PluginEvent::PersonAdded {
            name: person.display_name(),
        });
        Ok(person)
    }

    /// Create an individual and exactly one explicitly directed family link.
    /// Both records commit together; notify plugins only after commit.
    pub fn add_related_person(
        &self,
        anchor: &PersonId,
        person: Person,
        rel_type: RelationshipType,
        relative_first: bool,
        notes: Option<&str>,
    ) -> KinforgeResult<(Person, Relationship)> {
        validation::validate_person(&person)?;
        let (first, second) = if relative_first {
            (person.id.clone(), anchor.clone())
        } else {
            (anchor.clone(), person.id.clone())
        };
        let mut rel = Relationship::new(rel_type, first, second);
        rel.notes = notes.map(str::to_owned);
        validation::validate_relationship(&rel)?;
        self.db.atomic(|| {
            self.db.get_person(anchor)?;
            self.db.insert_person(&person)?;
            self.db.insert_relationship(&rel)?;
            Ok(())
        })?;
        self.fire(PluginEvent::PersonAdded {
            name: person.display_name(),
        });
        self.fire(PluginEvent::RelationshipAdded {
            rel_type: rel.rel_type.to_string(),
        });
        Ok((person, rel))
    }

    /// Add an additional name to an existing person.
    pub fn add_name_to_person(
        &self,
        person_id: &PersonId,
        given: Option<&str>,
        surname: Option<&str>,
        name_type: NameType,
    ) -> KinforgeResult<Person> {
        self.protected_atomic(true, || {
            let mut person = self.db.get_person(person_id)?;
            person.names.push(PersonName {
                given: given.map(|s| s.to_string()),
                surname: surname.map(|s| s.to_string()),
                name_type,
                prefix: None,
                suffix: None,
            });
            validation::validate_person(&person)?;
            self.db.update_person(&person)?;
            Ok(person)
        })
    }

    /// Edit a name entry in-place by zero-based index.
    ///
    /// Only the supplied fields are changed; pass `None` to leave a field
    /// unchanged.  Pass `Some(None)` to clear a given/surname field.
    pub fn update_name_on_person(
        &self,
        person_id: &PersonId,
        index: usize,
        given: Option<Option<String>>,
        surname: Option<Option<String>>,
        name_type: Option<NameType>,
    ) -> KinforgeResult<Person> {
        self.protected_atomic(true, || {
            let mut person = self.db.get_person(person_id)?;
            let entry = person
                .names
                .get_mut(index)
                .ok_or_else(|| KinforgeError::InvalidField {
                    field: "name index".to_string(),
                    value: index.to_string(),
                })?;
            if let Some(g) = given {
                entry.given = g;
            }
            if let Some(s) = surname {
                entry.surname = s;
            }
            if let Some(nt) = name_type {
                entry.name_type = nt;
            }
            validation::validate_person(&person)?;
            self.db.update_person(&person)?;
            Ok(person)
        })
    }

    /// Remove a name entry by zero-based index.
    ///
    /// The primary name (index 0) can only be removed if there is at least
    /// one other name remaining.
    pub fn delete_name_from_person(
        &self,
        person_id: &PersonId,
        index: usize,
    ) -> KinforgeResult<Person> {
        self.protected_atomic(true, || {
            let mut person = self.db.get_person(person_id)?;
            if person.names.len() <= 1 && index == 0 {
                return Err(KinforgeError::InvalidField {
                    field: "name index".to_string(),
                    value: "cannot delete the only name; delete the person instead".to_string(),
                });
            }
            if index >= person.names.len() {
                return Err(KinforgeError::InvalidField {
                    field: "name index".to_string(),
                    value: format!("{} (person has {} name(s))", index, person.names.len()),
                });
            }
            person.names.remove(index);
            self.db.update_person(&person)?;
            Ok(person)
        })
    }

    /// Search person notes and event notes for `query` (case-insensitive).
    ///
    /// Returns a flat list of `(entity_kind, display_label, notes_text)`.
    pub fn search_notes(&self, query: &str) -> KinforgeResult<Vec<NotesMatch>> {
        let q = query.to_lowercase();
        let mut results = Vec::new();

        for person in self.db.list_people()? {
            if let Some(ref notes) = person.notes {
                if notes.to_lowercase().contains(&q) {
                    results.push(NotesMatch {
                        kind: "Person".to_string(),
                        id: person.id.to_string(),
                        label: person.display_name(),
                        notes: notes.clone(),
                    });
                }
            }
            // Also search event notes for this person
            for event in self.db.list_events_for_person(&person.id)? {
                if let Some(ref notes) = event.notes {
                    if notes.to_lowercase().contains(&q) {
                        results.push(NotesMatch {
                            kind: "Event".to_string(),
                            id: event.id.to_string(),
                            label: format!("{} — {}", person.display_name(), event.event_type),
                            notes: notes.clone(),
                        });
                    }
                }
            }
        }

        Ok(results)
    }

    pub fn update_person(&self, person: Person) -> KinforgeResult<Person> {
        validation::validate_person(&person)?;
        self.protected_atomic(true, || {
            self.db.update_person(&person)?;
            Ok(person)
        })
    }

    /// Reject stale desktop edits instead of silently overwriting other changes.
    pub fn update_person_checked(
        &self,
        original: &Person,
        updated: Person,
    ) -> KinforgeResult<Person> {
        if original.id != updated.id {
            return Err(KinforgeError::Validation(
                "Person editor cannot change identity".into(),
            ));
        }
        validation::validate_person(&updated)?;
        self.protected_atomic(original!=&updated,|| {
            if self.db.get_person(&original.id)? != *original {
                return Err(KinforgeError::Validation("Person changed since editing began. Reopen the record and review both versions.".into()));
            }
            if original != &updated { self.db.update_person(&updated)?; }
            Ok(updated)
        })
    }

    pub fn get_person(&self, id: &PersonId) -> KinforgeResult<Person> {
        self.db.get_person(id)
    }

    pub fn list_people(&self) -> KinforgeResult<Vec<Person>> {
        self.db.list_people()
    }

    pub fn create_person_group(&self, name: &str) -> KinforgeResult<PersonGroup> {
        let group = PersonGroup::new(name.trim());
        self.db.insert_person_group(&group)?;
        Ok(group)
    }
    pub fn set_person_bookmark(&self, person: &PersonId, bookmarked: bool) -> KinforgeResult<()> {
        if bookmarked {
            self.db.set_person_bookmark(person, true)
        } else {
            self.protected_atomic(true, || self.db.set_person_bookmark(person, false))
        }
    }

    pub fn list_person_groups(&self) -> KinforgeResult<Vec<PersonGroup>> {
        self.db.list_person_groups()
    }
    pub fn set_person_group_member(
        &self,
        group: &PersonGroupId,
        person: &PersonId,
        member: bool,
    ) -> KinforgeResult<()> {
        if member {
            self.db.set_person_group_member(group, person, true)
        } else {
            self.protected_atomic(true, || {
                self.db.set_person_group_member(group, person, false)
            })
        }
    }
    pub fn rename_person_group(&self, group: &PersonGroupId, name: &str) -> KinforgeResult<()> {
        self.protected_atomic(true, || self.db.rename_person_group(group, name))
    }
    pub fn delete_empty_person_group(&self, group: &PersonGroupId) -> KinforgeResult<()> {
        self.protected_atomic(true, || self.db.delete_empty_person_group(group))
    }

    pub fn delete_person(&self, id: &PersonId) -> KinforgeResult<()> {
        self.protected_atomic(true, || self.db.delete_person(id))
    }

    // ── ID resolution (full UUID or unambiguous prefix) ────────────────────

    /// Resolve a person ID from a full UUID string or a short unambiguous prefix.
    pub fn resolve_person_id(&self, input: &str) -> KinforgeResult<PersonId> {
        if let Ok(pid) = PersonId::from_str(input) {
            return Ok(pid);
        }
        self.db.find_person_by_id_prefix(input).map(|p| p.id)
    }

    /// Resolve an event ID from a full UUID string or a short unambiguous prefix.
    pub fn resolve_event_id(&self, input: &str) -> KinforgeResult<EventId> {
        if let Ok(eid) = EventId::from_str(input) {
            return Ok(eid);
        }
        self.db.find_event_by_id_prefix(input).map(|e| e.id)
    }

    /// Resolve a place ID from a full UUID string or a short unambiguous prefix.
    pub fn resolve_place_id(&self, input: &str) -> KinforgeResult<PlaceId> {
        if let Ok(pid) = PlaceId::from_str(input) {
            return Ok(pid);
        }
        self.db.find_place_by_id_prefix(input).map(|p| p.id)
    }

    /// Resolve a relationship ID from a full UUID string or a short unambiguous prefix.
    pub fn resolve_relationship_id(&self, input: &str) -> KinforgeResult<RelationshipId> {
        if let Ok(rid) = RelationshipId::from_str(input) {
            return Ok(rid);
        }
        self.db.find_relationship_by_id_prefix(input).map(|r| r.id)
    }

    /// Resolve a source ID from a full UUID string or a short unambiguous prefix.
    pub fn resolve_source_id(&self, input: &str) -> KinforgeResult<SourceId> {
        if let Ok(sid) = SourceId::from_str(input) {
            return Ok(sid);
        }
        self.db.find_source_by_id_prefix(input).map(|s| s.id)
    }

    /// Resolve a citation ID from a full UUID string or a short unambiguous prefix.
    pub fn resolve_citation_id(&self, input: &str) -> KinforgeResult<CitationId> {
        if let Ok(cid) = CitationId::from_str(input) {
            return Ok(cid);
        }
        self.db.find_citation_by_id_prefix(input).map(|c| c.id)
    }

    // ── Convenience family-link methods ───────────────────────────────────

    /// Record that `parent_id` is a parent of `child_id`.
    pub fn add_parent(
        &self,
        child_id: PersonId,
        parent_id: PersonId,
        notes: Option<&str>,
    ) -> KinforgeResult<Relationship> {
        self.add_relationship(RelationshipType::ParentChild, parent_id, child_id, notes)
    }

    /// Record that `child_id` is a child of `parent_id`.
    pub fn add_child(
        &self,
        parent_id: PersonId,
        child_id: PersonId,
        notes: Option<&str>,
    ) -> KinforgeResult<Relationship> {
        self.add_relationship(RelationshipType::ParentChild, parent_id, child_id, notes)
    }

    /// Record a spouse relationship between two people.
    pub fn add_spouse(
        &self,
        person1_id: PersonId,
        person2_id: PersonId,
        notes: Option<&str>,
    ) -> KinforgeResult<Relationship> {
        self.add_relationship(RelationshipType::Spouse, person1_id, person2_id, notes)
    }

    /// Explicit caller-selected merge using the same checked transaction as the desktop.
    pub fn merge_person(
        &self,
        source_id: &PersonId,
        target_id: &PersonId,
    ) -> KinforgeResult<Person> {
        let review = self.review_person_merge(source_id, target_id)?;
        Ok(self.commit_person_merge(&review)?.person)
    }

    // ── Data integrity check ───────────────────────────────────────────────

    /// Run a sweep of the database looking for common data quality problems.
    pub fn check_integrity(&self) -> KinforgeResult<Vec<IntegrityIssue>> {
        let mut issues: Vec<IntegrityIssue> = Vec::new();
        // Detect old biological cycles without deleting or rewriting evidence.
        let relationships = self.db.list_all_relationships()?;
        let mut children = std::collections::HashMap::<PersonId, Vec<PersonId>>::new();
        for r in &relationships {
            if r.rel_type == RelationshipType::ParentChild {
                children
                    .entry(r.person1_id.clone())
                    .or_default()
                    .push(r.person2_id.clone());
            }
        }
        for r in &relationships {
            let mut cyclic = r.person1_id == r.person2_id;
            if !cyclic && r.rel_type == RelationshipType::ParentChild {
                let mut todo = vec![r.person2_id.clone()];
                let mut visited = std::collections::HashSet::new();
                while let Some(id) = todo.pop() {
                    if id == r.person1_id {
                        cyclic = true;
                        break;
                    }
                    if visited.insert(id.clone()) {
                        if let Some(next) = children.get(&id) {
                            todo.extend(next.iter().cloned());
                        }
                    }
                }
            }
            if cyclic {
                issues.push(IntegrityIssue {
                    severity: "error",
                    entity_type: "Relationship".into(),
                    id: r.id.to_string(),
                    message:
                        "Self relationship or biological ancestry cycle; review supporting evidence"
                            .into(),
                });
            }
        }

        // People with no names
        for person in self.db.list_people()? {
            if person.names.is_empty() {
                issues.push(IntegrityIssue {
                    severity: "error",
                    entity_type: "Person".to_string(),
                    id: person.id.to_string(),
                    message: "has no names".to_string(),
                });
            } else if person.display_name() == "(unnamed)" {
                issues.push(IntegrityIssue {
                    severity: "warning",
                    entity_type: "Person".to_string(),
                    id: person.id.to_string(),
                    message: "primary name has no given or surname".to_string(),
                });
            }

            // People with no events at all
            let events = self.db.list_events_for_person(&person.id)?;
            if events.is_empty() {
                issues.push(IntegrityIssue {
                    severity: "warning",
                    entity_type: "Person".to_string(),
                    id: person.id.to_string(),
                    message: format!(
                        "{} has no events (no birth, death, or any other event)",
                        person.display_name()
                    ),
                });
            }

            // Events with no date
            for event in &events {
                if event.date.is_none() {
                    issues.push(IntegrityIssue {
                        severity: "warning",
                        entity_type: "Event".to_string(),
                        id: event.id.to_string(),
                        message: format!(
                            "{} event for {} has no date",
                            event.event_type,
                            person.display_name()
                        ),
                    });
                }
            }

            // People with no relationships
            let rels = self.db.list_relationships_for_person(&person.id)?;
            if rels.is_empty() {
                issues.push(IntegrityIssue {
                    severity: "warning",
                    entity_type: "Person".to_string(),
                    id: person.id.to_string(),
                    message: format!(
                        "{} has no relationships (not linked to any parent, child, or spouse)",
                        person.display_name()
                    ),
                });
            }

            // Birth date after death date
            let birth_date = events
                .iter()
                .find(|e| matches!(e.event_type, EventType::Birth))
                .and_then(|e| e.date.as_ref())
                .and_then(|d| match d {
                    EventDate::Exact(nd) | EventDate::Approximate(nd) => Some(*nd),
                    _ => None,
                });
            let death_date = events
                .iter()
                .find(|e| matches!(e.event_type, EventType::Death))
                .and_then(|e| e.date.as_ref())
                .and_then(|d| match d {
                    EventDate::Exact(nd) | EventDate::Approximate(nd) => Some(*nd),
                    _ => None,
                });
            if let (Some(b), Some(d)) = (birth_date, death_date) {
                if b > d {
                    issues.push(IntegrityIssue {
                        severity: "error",
                        entity_type: "Person".to_string(),
                        id: person.id.to_string(),
                        message: format!(
                            "{} has birth date ({}) after death date ({})",
                            person.display_name(),
                            b.iso(),
                            d.iso()
                        ),
                    });
                }
            }

            // Duplicate events (same type on same person)
            let mut seen_types: std::collections::HashSet<String> =
                std::collections::HashSet::new();
            for event in &events {
                let key = event.event_type.to_string();
                // Only flag duplicates for singleton event types
                let singleton = matches!(
                    event.event_type,
                    EventType::Birth
                        | EventType::Death
                        | EventType::Burial
                        | EventType::Baptism
                        | EventType::Christening
                        | EventType::AdultChristening
                );
                if singleton && !seen_types.insert(key.clone()) {
                    issues.push(IntegrityIssue {
                        severity: "warning",
                        entity_type: "Event".to_string(),
                        id: event.id.to_string(),
                        message: format!(
                            "duplicate {} event for {} (multiple {} events recorded)",
                            key,
                            person.display_name(),
                            key
                        ),
                    });
                }
            }
        }

        // Orphan sources: sources with zero citations
        for source in self.db.list_sources()? {
            let citations = self.db.list_citations_for_source(&source.id)?;
            if citations.is_empty() {
                issues.push(IntegrityIssue {
                    severity: "warning",
                    entity_type: "Source".to_string(),
                    id: source.id.to_string(),
                    message: format!(
                        "'{}' has no citations — not referenced by any event",
                        source.title
                    ),
                });
            }
        }

        // Duplicate people: two people with the same given + surname (case-insensitive)
        {
            use std::collections::HashMap;
            let all = self.db.list_people()?;
            // Map normalised "given|surname" -> list of person IDs
            let mut name_map: HashMap<String, Vec<String>> = HashMap::new();
            for person in &all {
                if let Some(name) = person.names.first() {
                    let given = name.given.as_deref().unwrap_or("").to_lowercase();
                    let surname = name.surname.as_deref().unwrap_or("").to_lowercase();
                    if !given.is_empty() || !surname.is_empty() {
                        let key = format!("{}|{}", given, surname);
                        name_map.entry(key).or_default().push(person.id.to_string());
                    }
                }
            }
            for (key, ids) in &name_map {
                if ids.len() > 1 {
                    let parts: Vec<&str> = key.splitn(2, '|').collect();
                    let display = format!("{} {}", parts[0], parts[1]).trim().to_string();
                    issues.push(IntegrityIssue {
                        severity: "warning",
                        entity_type: "Person".to_string(),
                        id: ids[0].clone(),
                        message: format!(
                            "possible duplicate: {} people share the name '{}' — consider `person merge`",
                            ids.len(),
                            display
                        ),
                    });
                }
            }
        }

        Ok(issues)
    }

    // ── Events ─────────────────────────────────────────────────────────────

    pub fn add_event(
        &self,
        person_id: PersonId,
        event_type: EventType,
        date: Option<EventDate>,
        place_name: Option<&str>,
        notes: Option<&str>,
    ) -> KinforgeResult<Event> {
        let event = self.db.atomic(|| {
            self.db.get_person(&person_id)?;
            let mut event = Event::new(event_type, person_id);
            event.date = date;
            event.notes = notes.map(str::to_owned);
            validation::validate_event(&event)?;
            event.place_id = if let Some(name) = place_name {
                Some(self.find_or_create_place(name)?)
            } else {
                None
            };
            self.db.insert_event(&event)?;
            Ok(event)
        })?;
        let person_name = self
            .db
            .get_person(&event.person_id)
            .map(|p| p.display_name())
            .unwrap_or_default();
        self.fire(PluginEvent::EventAdded {
            event_type: event.event_type.to_string(),
            person_name,
        });
        Ok(event)
    }

    /// Select an existing place by identity; never create an ambiguous duplicate.
    pub fn add_event_at_place(
        &self,
        person_id: PersonId,
        event_type: EventType,
        date: Option<EventDate>,
        place_id: Option<PlaceId>,
        notes: Option<&str>,
    ) -> KinforgeResult<Event> {
        let event = self.db.atomic(|| {
            self.db.get_person(&person_id)?;
            if let Some(id) = &place_id {
                self.db.get_place(id)?;
            }
            let mut event = Event::new(event_type, person_id);
            event.date = date;
            event.place_id = place_id;
            event.notes = notes.map(str::to_owned);
            self.db.insert_event(&event)?;
            Ok(event)
        })?;
        let person_name = self.db.get_person(&event.person_id)?.display_name();
        self.fire(PluginEvent::EventAdded {
            event_type: event.event_type.to_string(),
            person_name,
        });
        Ok(event)
    }

    pub fn update_event(&self, event: Event) -> KinforgeResult<Event> {
        validation::validate_event(&event)?;
        self.protected_atomic(true, || {
            self.db.update_event(&event)?;
            Ok(event)
        })
    }

    pub fn update_event_checked(&self, original: &Event, updated: Event) -> KinforgeResult<Event> {
        if original.id != updated.id
            || original.person_id != updated.person_id
            || original.partner_id != updated.partner_id
            || original.additional_parent_id != updated.additional_parent_id
        {
            return Err(KinforgeError::Validation(
                "Event editor cannot change event or person identity".into(),
            ));
        }
        validation::validate_event(&updated)?;
        self.protected_atomic(original!=&updated,|| {
            if self.db.get_event(&original.id)? != *original {
                return Err(KinforgeError::Validation("Event changed since editing began. Reopen the record and review both versions.".into()));
            }
            if original != &updated { self.db.update_event(&updated)?; }
            Ok(updated)
        })
    }

    pub fn delete_event(&self, id: &EventId) -> KinforgeResult<()> {
        self.protected_atomic(true, || self.db.delete_event(id))
    }

    pub fn list_events_for_person(&self, person_id: &PersonId) -> KinforgeResult<Vec<Event>> {
        self.db.list_events_for_person(person_id)
    }

    pub fn get_event(&self, id: &EventId) -> KinforgeResult<Event> {
        self.db.get_event(id)
    }

    // ── Places ─────────────────────────────────────────────────────────────

    pub fn add_place(
        &self,
        name: &str,
        latitude: Option<f64>,
        longitude: Option<f64>,
        parent_id: Option<PlaceId>,
    ) -> KinforgeResult<Place> {
        let mut place = Place::new(name);
        place.latitude = latitude;
        place.longitude = longitude;
        place.parent_id = parent_id;
        validation::validate_place(&place)?;
        self.db.insert_place(&place)?;
        Ok(place)
    }

    pub fn get_place(&self, id: &PlaceId) -> KinforgeResult<Place> {
        self.db.get_place(id)
    }

    pub fn update_place(&self, place: Place) -> KinforgeResult<Place> {
        validation::validate_place(&place)?;
        self.protected_atomic(true, || {
            self.db.update_place(&place)?;
            Ok(place)
        })
    }

    pub fn update_place_checked(&self, original: &Place, updated: Place) -> KinforgeResult<Place> {
        if original.id != updated.id {
            return Err(KinforgeError::Validation(
                "Place identity cannot change".into(),
            ));
        }
        validation::validate_place(&updated)?;
        self.protected_atomic(original != &updated, || {
            if self.db.get_place(&original.id)? != *original {
                return Err(KinforgeError::Validation(
                    "Place changed since editing began; reopen and review".into(),
                ));
            }
            if original != &updated {
                self.db.update_place(&updated)?;
            }
            Ok(updated)
        })
    }

    /// Append a sourced historical assertion, never replace an earlier one.
    /// Validate and reject exact duplicates under the same writer reservation.
    pub fn add_jurisdiction_evidence(&self, record: &JurisdictionRecord) -> KinforgeResult<()> {
        record.validate()?;
        self.db.write_reserved(|| {
            self.db.get_place(&record.place_id)?;
            if self
                .db
                .list_jurisdictions_for_place(&record.place_id)?
                .iter()
                .any(|old| {
                    old.place_id == record.place_id
                        && old.from == record.from
                        && old.to == record.to
                        && old.category == record.category
                        && old.name == record.name
                        && old.provenance == record.provenance
                })
            {
                return Err(KinforgeError::Validation(
                    "Identical jurisdiction evidence already exists".into(),
                ));
            }
            self.db.insert_jurisdiction(record)
        })
    }

    /// Append a separately sourced assertion only to the exact reviewed place.
    /// Concurrent alternatives are retained; they never replace the recorded place.
    pub fn add_locality_assertion(
        &self,
        original: &Place,
        record: &LocalityAssertion,
    ) -> KinforgeResult<()> {
        record.validate()?;
        self.db.write_reserved(|| {
            if original.id != record.place_id || self.db.get_place(&original.id)? != *original {
                return Err(KinforgeError::Validation(
                    "Locality changed since review; reopen and review".into(),
                ));
            }
            if self
                .db
                .list_locality_assertions_for_place(&original.id)?
                .iter()
                .any(|old| old.same_assertion(record))
            {
                return Err(KinforgeError::Validation(
                    "Identical locality assertion already exists".into(),
                ));
            }
            self.db.insert_locality_assertion(record)
        })
    }

    pub fn review_place_merge(
        &self,
        source: &PlaceId,
        target: &PlaceId,
    ) -> KinforgeResult<PlaceMergeReview> {
        self.db.review_place_merge(source, target)
    }

    pub fn commit_place_merge(&self, review: &PlaceMergeReview) -> KinforgeResult<Place> {
        self.db.write_reserved(|| {
            if self
                .db
                .review_place_merge(&review.source.id, &review.target.id)?
                != *review
            {
                return Err(KinforgeError::Validation(
                    "Locality records or dependencies changed; review again".into(),
                ));
            }
            self.recovery_snapshot()?;
            self.db.merge_place_checked(review)
        })
    }

    pub fn delete_place(&self, id: &PlaceId) -> KinforgeResult<()> {
        self.protected_atomic(true, || self.db.delete_place(id))
    }

    pub fn list_places(&self) -> KinforgeResult<Vec<Place>> {
        self.db.list_places()
    }

    /// Find a place by exact name (case-insensitive) or create it if absent.
    /// Reuse a uniquely named place. Ambiguous identities require an explicit ID.
    /// The lookup and possible insertion share a transaction.
    pub fn find_or_create_place(&self, name: &str) -> KinforgeResult<PlaceId> {
        let name = name.trim();
        let proposed = Place::new(name);
        validation::validate_place(&proposed)?;
        self.db.atomic(|| {
            let lower = name.to_lowercase();
            let mut matches = self
                .db
                .list_places()?
                .into_iter()
                .filter(|p| p.name.trim().to_lowercase() == lower);
            if let Some(existing) = matches.next() {
                if matches.next().is_some() {
                    return Err(KinforgeError::Validation(
                        "Multiple places share this name; select the intended place by ID".into(),
                    ));
                }
                return Ok(existing.id);
            }
            self.db.insert_place(&proposed)?;
            Ok(proposed.id)
        })
    }

    // ── Relationships ──────────────────────────────────────────────────────

    pub fn add_relationship(
        &self,
        rel_type: RelationshipType,
        person1_id: PersonId,
        person2_id: PersonId,
        notes: Option<&str>,
    ) -> KinforgeResult<Relationship> {
        let mut rel = Relationship::new(rel_type, person1_id, person2_id);
        rel.notes = notes.map(|s| s.to_string());
        validation::validate_relationship(&rel)?;
        self.db.insert_relationship(&rel)?;
        self.fire(PluginEvent::RelationshipAdded {
            rel_type: rel.rel_type.to_string(),
        });
        Ok(rel)
    }

    /// Link two existing, explicitly selected records without silently
    /// duplicating an already recorded link. Other relationship types and
    /// opposite directed links remain distinct records.
    pub fn link_existing_relative(
        &self,
        rel_type: RelationshipType,
        person1_id: PersonId,
        person2_id: PersonId,
        notes: Option<&str>,
    ) -> KinforgeResult<Relationship> {
        let mut rel = Relationship::new(rel_type, person1_id, person2_id);
        rel.notes = notes.map(str::to_owned);
        validation::validate_relationship(&rel)?;
        self.db.atomic(|| {
            self.db.get_person(&rel.person1_id)?;
            self.db.get_person(&rel.person2_id)?;
            let symmetric = matches!(
                rel.rel_type,
                RelationshipType::Spouse | RelationshipType::Sibling | RelationshipType::HalfSibling
            );
            let existing = self.db.list_relationships_for_person(&rel.person1_id)?;
            if existing.iter().any(|record| {
                record.rel_type == rel.rel_type
                    && ((record.person1_id == rel.person1_id
                        && record.person2_id == rel.person2_id)
                        || (symmetric && record.person1_id == rel.person2_id
                            && record.person2_id == rel.person1_id))
            }) {
                return Err(KinforgeError::Validation(
                    "This relationship already exists. Review its recorded evidence before editing it.".into(),
                ));
            }
            self.db.insert_relationship(&rel)
        })?;
        self.fire(PluginEvent::RelationshipAdded {
            rel_type: rel.rel_type.to_string(),
        });
        Ok(rel)
    }

    pub fn delete_relationship(&self, id: &RelationshipId) -> KinforgeResult<()> {
        self.protected_atomic(true, || self.db.delete_relationship(id))
    }

    /// Compare the reviewed record under the same write reservation as removal.
    pub fn delete_relationship_checked(&self, expected: &Relationship) -> KinforgeResult<()> {
        self.protected_atomic(true, || {
            if self.db.get_relationship(&expected.id)? != *expected {
                return Err(KinforgeError::Validation(
                    "Relationship changed; review before removal".into(),
                ));
            }
            self.db.delete_relationship(&expected.id)
        })
    }

    pub fn get_relationship(&self, id: &RelationshipId) -> KinforgeResult<Relationship> {
        self.db.get_relationship(id)
    }

    pub fn update_relationship(&self, rel: Relationship) -> KinforgeResult<Relationship> {
        validation::validate_relationship(&rel)?;
        self.protected_atomic(true, || {
            self.db.update_relationship(&rel)?;
            Ok(rel)
        })
    }

    pub fn update_relationship_checked(
        &self,
        original: &Relationship,
        updated: Relationship,
    ) -> KinforgeResult<Relationship> {
        if original.id != updated.id {
            return Err(KinforgeError::Validation(
                "Relationship identity cannot change".into(),
            ));
        }
        validation::validate_relationship(&updated)?;
        self.protected_atomic(original != &updated, || {
            if self.db.get_relationship(&original.id)? != *original {
                return Err(KinforgeError::Validation(
                    "Relationship changed since editing began. Reopen and review both versions."
                        .into(),
                ));
            }
            if original != &updated {
                self.db.update_relationship(&updated)?;
            }
            Ok(updated)
        })
    }

    pub fn list_relationships_for_person(
        &self,
        person_id: &PersonId,
    ) -> KinforgeResult<Vec<Relationship>> {
        self.db.list_relationships_for_person(person_id)
    }

    // ── Sources ─────────────────────────────────────────────────────────────

    pub fn create_claim(&self, claim: EvidenceClaim) -> KinforgeResult<EvidenceClaim> {
        self.db.insert_claim(&claim)?;
        Ok(claim)
    }

    pub fn list_claims(&self) -> KinforgeResult<Vec<EvidenceClaim>> {
        self.db.list_claims()
    }

    pub fn update_claim_checked(
        &self,
        original: &EvidenceClaim,
        updated: EvidenceClaim,
    ) -> KinforgeResult<EvidenceClaim> {
        if original.id != updated.id
            || original.person_id != updated.person_id
            || original.source_id != updated.source_id
        {
            return Err(KinforgeError::Validation(
                "Claim identity, person and source cannot change; add a separate claim".into(),
            ));
        }
        updated.validate()?;
        self.protected_atomic(original != &updated, || {
            if self.db.get_claim(&original.id)? != *original {
                return Err(KinforgeError::Validation(
                    "Claim changed since editing began; reopen and review".into(),
                ));
            }
            if original != &updated {
                self.db.update_claim(&updated)?;
            }
            Ok(updated)
        })
    }

    /// Create a separate archival identity without guessing links from text.
    pub fn add_archival_repository(
        &self,
        record: RepositoryRecord,
    ) -> KinforgeResult<RepositoryRecord> {
        record.validate()?;
        self.db.insert_archival_repository(&record)?;
        Ok(record)
    }

    pub fn update_archival_repository_checked(
        &self,
        original: &RepositoryRecord,
        updated: RepositoryRecord,
    ) -> KinforgeResult<RepositoryRecord> {
        if original.id != updated.id {
            return Err(KinforgeError::Validation(
                "Archival repository identity cannot change".into(),
            ));
        }
        updated.validate()?;
        self.db.write_reserved(|| {
            if self.db.get_archival_repository(&original.id)? != *original {
                return Err(KinforgeError::Validation(
                    "Archival repository changed; reopen and review".into(),
                ));
            }
            if original != &updated {
                self.recovery_snapshot()?;
                self.db.update_archival_repository(&updated)?;
            }
            Ok(updated)
        })
    }

    pub fn delete_archival_repository_checked(
        &self,
        original: &RepositoryRecord,
    ) -> KinforgeResult<()> {
        self.db.write_reserved(|| {
            if self.db.get_archival_repository(&original.id)? != *original {
                return Err(KinforgeError::Validation(
                    "Archival repository changed; reopen and review".into(),
                ));
            }
            if self
                .db
                .list_sources()?
                .iter()
                .any(|s| s.links_repository(&original.id))
            {
                return Err(KinforgeError::Validation(
                    "Archival repository is linked to sources; review and unlink them first".into(),
                ));
            }
            self.recovery_snapshot()?;
            self.db.delete_archival_repository(&original.id)
        })
    }

    pub fn add_source(
        &self,
        title: &str,
        author: Option<&str>,
        publication: Option<&str>,
        year: Option<i32>,
        repository: Option<&str>,
        notes: Option<&str>,
    ) -> KinforgeResult<Source> {
        let mut source = Source::new(title);
        source.author = author.map(|s| s.to_string());
        source.publication = publication.map(|s| s.to_string());
        source.year = year;
        source.repository = repository.map(|s| s.to_string());
        source.notes = notes.map(|s| s.to_string());
        self.add_source_record(source)
    }

    pub fn add_source_record(&self, source: Source) -> KinforgeResult<Source> {
        validation::validate_source(&source)?;
        self.db.insert_source(&source)?;
        Ok(source)
    }

    pub fn update_source(&self, source: Source) -> KinforgeResult<Source> {
        validation::validate_source(&source)?;
        self.protected_atomic(true, || {
            self.db.update_source(&source)?;
            Ok(source)
        })
    }

    pub fn update_source_checked(
        &self,
        original: &Source,
        updated: Source,
    ) -> KinforgeResult<Source> {
        if original.id != updated.id {
            return Err(KinforgeError::Validation(
                "Source identity cannot change".into(),
            ));
        }
        validation::validate_source(&updated)?;
        self.protected_atomic(original != &updated, || {
            if self.db.get_source(&original.id)? != *original {
                return Err(KinforgeError::Validation(
                    "Source changed since editing began. Reopen and review both versions.".into(),
                ));
            }
            if original != &updated {
                self.db.update_source(&updated)?;
            }
            Ok(updated)
        })
    }

    pub fn delete_source(&self, id: &SourceId) -> KinforgeResult<()> {
        self.protected_atomic(true, || self.db.delete_source(id))
    }

    pub fn get_source(&self, id: &SourceId) -> KinforgeResult<Source> {
        self.db.get_source(id)
    }

    pub fn list_sources(&self) -> KinforgeResult<Vec<Source>> {
        self.db.list_sources()
    }

    // ── Citations ──────────────────────────────────────────────────────────

    pub fn add_citation(
        &self,
        source_id: SourceId,
        event_id: EventId,
        page: Option<&str>,
        confidence: ConfidenceLevel,
        notes: Option<&str>,
    ) -> KinforgeResult<Citation> {
        let mut citation = Citation::new(source_id, event_id);
        citation.page = page.map(|s| s.to_string());
        citation.confidence = confidence;
        citation.notes = notes.map(|s| s.to_string());
        self.db.insert_citation(&citation)?;
        Ok(citation)
    }

    /// Create a new independently assessed citation from a reviewed template.
    /// Recheck both records under the writer reservation before inserting.
    pub fn reuse_citation_checked(
        &self,
        template: &Citation,
        destination: &Event,
        page: Option<&str>,
        confidence: ConfidenceLevel,
        notes: Option<&str>,
    ) -> KinforgeResult<Citation> {
        self.db.write_reserved(|| {
            if self.db.get_citation(&template.id)? != *template {
                return Err(KinforgeError::Validation(
                    "Citation template changed. Reopen and review the current record.".into(),
                ));
            }
            if self.db.get_event(&destination.id)? != *destination {
                return Err(KinforgeError::Validation(
                    "Destination event changed. Reopen and review the current event.".into(),
                ));
            }
            if template.event_id == destination.id {
                return Err(KinforgeError::Validation(
                    "Select a different destination event".into(),
                ));
            }
            self.db.get_source(&template.source_id)?;
            let mut draft = Citation::new(template.source_id.clone(), destination.id.clone());
            draft.page = page.map(str::to_owned);
            draft.confidence = confidence;
            draft.notes = notes.map(str::to_owned);
            if self
                .db
                .list_citations_for_event(&destination.id)?
                .iter()
                .any(|c| {
                    c.source_id == draft.source_id
                        && c.page == draft.page
                        && c.confidence == draft.confidence
                        && c.notes == draft.notes
                })
            {
                return Err(KinforgeError::Validation(
                    "An identical citation already exists on this event".into(),
                ));
            }
            self.db.insert_citation(&draft)?;
            Ok(draft)
        })
    }

    pub fn update_citation(&self, citation: Citation) -> KinforgeResult<Citation> {
        self.protected_atomic(true, || {
            self.db.update_citation(&citation)?;
            Ok(citation)
        })
    }

    pub fn update_citation_checked(
        &self,
        original: &Citation,
        updated: Citation,
    ) -> KinforgeResult<Citation> {
        if original.id != updated.id || original.event_id != updated.event_id {
            return Err(KinforgeError::Validation(
                "Citation or event identity cannot change".into(),
            ));
        }
        self.protected_atomic(original != &updated, || {
            if self.db.get_citation(&original.id)? != *original {
                return Err(KinforgeError::Validation(
                    "Citation changed since editing began. Reopen and review both versions.".into(),
                ));
            }
            if original != &updated {
                self.db.update_citation(&updated)?;
            }
            Ok(updated)
        })
    }

    pub fn delete_citation(&self, id: &CitationId) -> KinforgeResult<()> {
        self.protected_atomic(true, || self.db.delete_citation(id))
    }

    pub fn get_citation(&self, id: &CitationId) -> KinforgeResult<Citation> {
        self.db.get_citation(id)
    }

    pub fn list_citations_for_event(&self, event_id: &EventId) -> KinforgeResult<Vec<Citation>> {
        self.db.list_citations_for_event(event_id)
    }

    pub fn list_citations_for_source(&self, source_id: &SourceId) -> KinforgeResult<Vec<Citation>> {
        self.db.list_citations_for_source(source_id)
    }

    pub fn list_all_citations(&self) -> KinforgeResult<Vec<Citation>> {
        self.db.list_all_citations()
    }

    // ── Media ────────────────────────────────────────────────────────────────

    pub fn add_media(
        &self,
        title: &str,
        media_type: MediaType,
        path: Option<&str>,
        url: Option<&str>,
        description: Option<&str>,
        date: Option<&str>,
    ) -> KinforgeResult<Media> {
        let mut m = Media::new(title, media_type);
        m.path = path.map(|s| s.to_string());
        m.url = url.map(|s| s.to_string());
        m.description = description.map(|s| s.to_string());
        m.date = date.map(|s| s.to_string());
        self.create_media(m, None)
    }

    /// Create metadata or an external reference with an optional initial
    /// attachment. A failed attachment must leave no partial record.
    pub fn create_media(
        &self,
        media: Media,
        link: Option<(MediaEntityType, String)>,
    ) -> KinforgeResult<Media> {
        Self::validate_media(&media)?;
        self.db.atomic(|| {
            self.db.insert_media(&media)?;
            if let Some((kind, id)) = link {
                self.db
                    .insert_media_link(&MediaLink::new(media.id.clone(), kind, id))?;
            }
            Ok(media)
        })
    }

    fn validate_media(media: &Media) -> KinforgeResult<()> {
        if media.title.trim().is_empty() {
            return Err(KinforgeError::Validation("Media title is required".into()));
        }
        Ok(())
    }

    /// Import an actual document, independently of its original filesystem path.
    pub fn import_original(
        &self,
        title: &str,
        media_type: MediaType,
        path: &Path,
        link: Option<(MediaEntityType, String)>,
    ) -> KinforgeResult<Media> {
        self.preserve_media(Media::new(title, media_type), path, link)
    }

    /// Preserve exact original bytes alongside metadata and initial attachment.
    pub fn preserve_media(
        &self,
        media: Media,
        path: &Path,
        link: Option<(MediaEntityType, String)>,
    ) -> KinforgeResult<Media> {
        Self::validate_media(&media)?;
        let original =
            kinforge_storage::originals::ManagedOriginal::read_file(media.id.clone(), path)?;
        self.db.atomic(|| {
            self.db.insert_media(&media)?;
            self.db.insert_original(&original)?;
            if let Some((kind, id)) = link {
                self.db
                    .insert_media_link(&MediaLink::new(media.id.clone(), kind, id))?;
            }
            Ok(media)
        })
    }

    /// Preserve exactly the reviewed bytes. Duplicate detection and insertion share
    /// one reserved write transaction, including any explicit source association.
    /// A duplicate is not silently attached or renamed.
    pub fn preserve_reviewed_media(
        &self,
        media: Media,
        path: &Path,
        expected_sha256: &str,
        link: Option<(MediaEntityType, String)>,
    ) -> KinforgeResult<Option<Media>> {
        Self::validate_media(&media)?;
        let original =
            kinforge_storage::originals::ManagedOriginal::read_file(media.id.clone(), path)?;
        if original.sha256 != expected_sha256 {
            return Err(KinforgeError::Validation(
                "Original changed since import review; scan again".into(),
            ));
        }
        self.db.write_reserved(|| {
            if self
                .db
                .list_original_info()?
                .iter()
                .any(|existing| existing.sha256 == original.sha256)
            {
                return Ok(None);
            }
            self.db.insert_media(&media)?;
            self.db.insert_original(&original)?;
            if let Some((kind, id)) = link {
                self.db
                    .insert_media_link(&MediaLink::new(media.id.clone(), kind, id))?;
            }
            Ok(Some(media))
        })
    }

    pub fn list_original_info(
        &self,
    ) -> KinforgeResult<Vec<kinforge_storage::originals::OriginalInfo>> {
        self.db.list_original_info()
    }

    /// Extract the verified original to an explicitly selected, unused filename.
    pub fn extract_original(&self, id: &MediaId, output: &Path) -> KinforgeResult<()> {
        use std::io::Write;
        let original = self.db.get_original(id)?;
        kinforge_storage::backup::publish_new_file(output, |file| {
            file.write_all(&original.bytes)?;
            Ok(())
        })
    }

    pub fn update_media(&self, media: Media) -> KinforgeResult<Media> {
        Self::validate_media(&media)?;
        self.protected_atomic(true, || {
            self.db.update_media(&media)?;
            Ok(media)
        })
    }

    pub fn update_media_checked(&self, original: &Media, updated: Media) -> KinforgeResult<Media> {
        if original.id != updated.id {
            return Err(KinforgeError::Validation(
                "Media identity cannot change".into(),
            ));
        }
        Self::validate_media(&updated)?;
        self.protected_atomic(original != &updated, || {
            if self.db.get_media(&original.id)? != *original {
                return Err(KinforgeError::Validation(
                    "Media changed since editing began; reopen and review".into(),
                ));
            }
            if original != &updated {
                self.db.update_media(&updated)?;
            }
            Ok(updated)
        })
    }

    /// Add an immutable original to an existing reference. Never replace a
    /// previously preserved original, even when the filename is identical.
    pub fn preserve_existing_media(&self, expected: &Media, path: &Path) -> KinforgeResult<()> {
        let original =
            kinforge_storage::originals::ManagedOriginal::read_file(expected.id.clone(), path)?;
        self.db.write_reserved(|| {
            if self.db.get_media(&expected.id)? != *expected {
                return Err(KinforgeError::Validation(
                    "Media changed since editing began; reopen and review".into(),
                ));
            }
            self.db.insert_original(&original)
        })
    }

    pub fn delete_media_checked(
        &self,
        expected: &Media,
        expected_links: &[MediaLink],
        expected_original: bool,
    ) -> KinforgeResult<()> {
        self.protected_atomic(true, || {
            if self.db.get_media(&expected.id)? != *expected
                || self.db.list_media_links_for_media(&expected.id)? != expected_links
                || self
                    .db
                    .list_original_info()?
                    .iter()
                    .any(|o| o.media_id == expected.id)
                    != expected_original
            {
                return Err(KinforgeError::Validation(
                    "Media or attachments changed; review before deletion".into(),
                ));
            }
            self.db.delete_media(&expected.id)
        })
    }

    pub fn detach_media_checked(&self, expected: &MediaLink) -> KinforgeResult<()> {
        self.protected_atomic(true, || {
            if !self
                .db
                .list_media_links_for_media(&expected.media_id)?
                .contains(expected)
            {
                return Err(KinforgeError::Validation(
                    "Attachment changed; review before detaching".into(),
                ));
            }
            self.db.delete_media_link(&expected.id)
        })
    }

    /// Verify a preserved original without exporting or modifying it.
    pub fn verify_original(&self, id: &MediaId) -> KinforgeResult<()> {
        self.db.get_original(id)?;
        Ok(())
    }

    pub fn delete_media(&self, id: &MediaId) -> KinforgeResult<()> {
        self.protected_atomic(true, || self.db.delete_media(id))
    }

    pub fn get_media(&self, id: &MediaId) -> KinforgeResult<Media> {
        self.db.get_media(id)
    }

    pub fn list_media(&self) -> KinforgeResult<Vec<Media>> {
        self.db.list_media()
    }

    /// Attach a media record to a person, event, or source.
    pub fn attach_media(
        &self,
        media_id: &MediaId,
        entity_type: MediaEntityType,
        entity_id: &str,
    ) -> KinforgeResult<MediaLink> {
        self.db.write_reserved(|| {
            self.db.get_media(media_id)?;
            if self
                .db
                .list_media_links_for_media(media_id)?
                .iter()
                .any(|l| l.entity_type == entity_type && l.entity_id == entity_id)
            {
                return Err(KinforgeError::Validation(
                    "This record already has that attachment".into(),
                ));
            }
            let link = MediaLink::new(media_id.clone(), entity_type, entity_id);
            self.db.insert_media_link(&link)?;
            Ok(link)
        })
    }

    pub fn detach_media(&self, link_id: &MediaLinkId) -> KinforgeResult<()> {
        self.protected_atomic(true, || self.db.delete_media_link(link_id))
    }

    pub fn list_media_for_person(&self, person_id: &PersonId) -> KinforgeResult<Vec<Media>> {
        self.db
            .list_media_for_entity(&MediaEntityType::Person, &person_id.as_str())
    }

    pub fn list_media_for_source(&self, source_id: &SourceId) -> KinforgeResult<Vec<Media>> {
        self.db
            .list_media_for_entity(&MediaEntityType::Source, &source_id.as_str())
    }

    pub fn list_media_for_event(&self, event_id: &EventId) -> KinforgeResult<Vec<Media>> {
        self.db
            .list_media_for_entity(&MediaEntityType::Event, &event_id.as_str())
    }

    pub fn list_media_links_for_media(&self, media_id: &MediaId) -> KinforgeResult<Vec<MediaLink>> {
        self.db.list_media_links_for_media(media_id)
    }

    /// Resolve a media ID from a full UUID or unambiguous prefix.
    pub fn resolve_media_id(&self, input: &str) -> KinforgeResult<MediaId> {
        if let Ok(id) = MediaId::from_str(input) {
            return Ok(id);
        }
        let all = self.db.list_media()?;
        let matches: Vec<_> = all
            .iter()
            .filter(|m| m.id.as_str().starts_with(input))
            .collect();
        match matches.len() {
            1 => Ok(matches[0].id.clone()),
            0 => Err(KinforgeError::NotFound {
                entity_type: "Media".to_string(),
                id: input.to_string(),
            }),
            _ => Err(KinforgeError::InvalidField {
                field: "media_id".to_string(),
                value: format!(
                    "prefix '{}' is ambiguous ({} matches)",
                    input,
                    matches.len()
                ),
            }),
        }
    }

    // ── Full-text search ──────────────────────────────────────────────────────

    /// Search all text content (names, notes, source titles, place names) using FTS5.
    /// Results are sorted by relevance (best match first).
    pub fn search_fulltext(&self, query: &str) -> KinforgeResult<Vec<FtsResult>> {
        self.db.search_fulltext(query)
    }

    pub fn search_fulltext_page(
        &self,
        query: &str,
        limit: u32,
        offset: u64,
    ) -> KinforgeResult<FtsPage> {
        self.db.search_fulltext_page(query, limit, offset)
    }

    // ── Relationship path finding ─────────────────────────────────────────────

    /// BFS through the relationship graph to find the shortest path between two people.
    /// Returns `None` if no connection exists.
    pub fn find_relationship_path(
        &self,
        from_id: &PersonId,
        to_id: &PersonId,
    ) -> KinforgeResult<Option<RelationshipPath>> {
        use std::collections::{HashMap, VecDeque};

        if from_id == to_id {
            let person = self.db.get_person(from_id)?;
            return Ok(Some(RelationshipPath {
                steps: vec![RelationshipStep {
                    person,
                    via_rel_type: None,
                    direction: None,
                }],
            }));
        }

        // BFS state: entity_id_str -> (parent_id_str, rel_type, person1_was_current)
        let mut parent: HashMap<String, (String, RelationshipType, bool)> = HashMap::new();
        let mut queue: VecDeque<PersonId> = VecDeque::new();

        parent.insert(
            from_id.as_str(),
            ("".to_string(), RelationshipType::Sibling, false),
        );
        queue.push_back(from_id.clone());
        let mut found = false;

        'bfs: while let Some(current) = queue.pop_front() {
            let rels = self.db.list_relationships_for_person(&current)?;
            for rel in rels {
                let neighbor = if rel.person1_id == current {
                    rel.person2_id.clone()
                } else {
                    rel.person1_id.clone()
                };
                let nkey = neighbor.as_str();
                if parent.contains_key(&nkey) {
                    continue;
                }
                parent.insert(
                    nkey.clone(),
                    (
                        current.as_str(),
                        rel.rel_type.clone(),
                        rel.person1_id == current,
                    ),
                );
                if neighbor == *to_id {
                    found = true;
                    break 'bfs;
                }
                queue.push_back(neighbor);
            }
        }

        if !found {
            return Ok(None);
        }

        // Reconstruct path: walk backwards from to_id to from_id
        let mut path_ids: Vec<(String, Option<RelationshipType>, Option<bool>)> = Vec::new();
        let mut current_key = to_id.as_str();
        loop {
            let (prev_key, rel_type, p1_was_prev) = parent.get(&current_key).unwrap();
            if prev_key.is_empty() {
                path_ids.push((current_key.clone(), None, None));
                break;
            }
            path_ids.push((
                current_key.clone(),
                Some(rel_type.clone()),
                Some(*p1_was_prev),
            ));
            current_key = prev_key.clone();
        }
        path_ids.reverse();

        // Build RelationshipStep list
        let mut steps: Vec<RelationshipStep> = Vec::new();
        for (id_str, via_rel, p1_was_prev) in path_ids {
            let pid =
                PersonId::from_str(&id_str).map_err(|e| KinforgeError::Storage(e.to_string()))?;
            let person = self.db.get_person(&pid)?;
            let direction = p1_was_prev.map(|was_p1| {
                if was_p1 {
                    RelationshipDirection::Person1ToPerson2
                } else {
                    RelationshipDirection::Person2ToPerson1
                }
            });
            steps.push(RelationshipStep {
                person,
                via_rel_type: via_rel,
                direction,
            });
        }

        Ok(Some(RelationshipPath { steps }))
    }
}

/// One step in a relationship path between two people.
#[derive(Debug, Clone)]
pub struct RelationshipStep {
    pub person: Person,
    /// The relationship that connected the previous step to this person (None for the start node)
    pub via_rel_type: Option<RelationshipType>,
    /// Whether the previous person was `person1` (→ person2) or `person2` (← person1)
    pub direction: Option<RelationshipDirection>,
}

/// Direction of a relationship in a path step.
#[derive(Debug, Clone, PartialEq)]
pub enum RelationshipDirection {
    Person1ToPerson2,
    Person2ToPerson1,
}

/// The complete path between two people through the relationship graph.
#[derive(Debug, Clone)]
pub struct RelationshipPath {
    pub steps: Vec<RelationshipStep>,
}

impl RelationshipPath {
    /// Describe each hop in human-readable form.
    pub fn describe(&self) -> Vec<String> {
        let mut lines = Vec::new();
        for (i, step) in self.steps.iter().enumerate() {
            if i == 0 {
                lines.push(step.person.display_name());
            } else {
                let rel_desc =
                    if let (Some(ref rt), Some(ref dir)) = (&step.via_rel_type, &step.direction) {
                        describe_path_rel(rt, dir)
                    } else {
                        "related to".to_string()
                    };
                lines.push(format!(
                    "  └─ {} → {}",
                    rel_desc,
                    step.person.display_name()
                ));
            }
        }
        lines
    }
}

fn describe_path_rel(rt: &RelationshipType, dir: &RelationshipDirection) -> String {
    use RelationshipDirection::*;
    match rt {
        RelationshipType::ParentChild => match dir {
            Person1ToPerson2 => "parent of".to_string(),
            Person2ToPerson1 => "child of".to_string(),
        },
        RelationshipType::AdoptiveParent => match dir {
            Person1ToPerson2 => "adoptive parent of".to_string(),
            Person2ToPerson1 => "adoptive child of".to_string(),
        },
        RelationshipType::StepParent => match dir {
            Person1ToPerson2 => "step-parent of".to_string(),
            Person2ToPerson1 => "step-child of".to_string(),
        },
        RelationshipType::Godparent => match dir {
            Person1ToPerson2 => "godparent of".to_string(),
            Person2ToPerson1 => "godchild of".to_string(),
        },
        RelationshipType::Foster => match dir {
            Person1ToPerson2 => "foster parent of".to_string(),
            Person2ToPerson1 => "foster child of".to_string(),
        },
        RelationshipType::Spouse => "spouse of".to_string(),
        RelationshipType::Sibling => "sibling of".to_string(),
        RelationshipType::HalfSibling => "half-sibling of".to_string(),
    }
}

// ── Research Tasks ────────────────────────────────────────────────────────────

impl Application {
    pub fn add_task(
        &self,
        description: &str,
        person_id: Option<PersonId>,
        priority: TaskPriority,
        notes: Option<&str>,
    ) -> KinforgeResult<Task> {
        let mut t = Task::new(description);
        t.person_id = person_id;
        t.priority = priority;
        t.notes = notes.map(|s| s.to_string());
        self.create_task(t)
    }

    pub fn create_task(&self, task: Task) -> KinforgeResult<Task> {
        if task.description.trim().is_empty() {
            return Err(KinforgeError::Validation(
                "Research task description is required".into(),
            ));
        }
        self.db.insert_task(&task)?;
        self.fire(PluginEvent::TaskAdded {
            description: task.description.clone(),
        });
        Ok(task)
    }

    pub fn get_task(&self, id: &TaskId) -> KinforgeResult<Task> {
        self.db.get_task(id)
    }

    pub fn update_task(&self, task: Task) -> KinforgeResult<Task> {
        if task.description.trim().is_empty() {
            return Err(KinforgeError::Validation(
                "Research task description is required".into(),
            ));
        }
        self.protected_atomic(true, || {
            self.db.update_task(&task)?;
            Ok(task)
        })
    }

    pub fn update_task_checked(&self, original: &Task, mut updated: Task) -> KinforgeResult<Task> {
        if original.id != updated.id || original.created != updated.created {
            return Err(KinforgeError::Validation(
                "Task identity and creation time cannot change".into(),
            ));
        }
        if updated.description.trim().is_empty() {
            return Err(KinforgeError::Validation(
                "Research task description is required".into(),
            ));
        }
        self.protected_atomic(original != &updated, || {
            if self.db.get_task(&original.id)? != *original {
                return Err(KinforgeError::Validation(
                    "Task changed since editing began. Reopen and review both versions.".into(),
                ));
            }
            if original != &updated {
                updated.touch();
                self.db.update_task(&updated)?;
            }
            Ok(updated)
        })
    }

    pub fn delete_task(&self, id: &TaskId) -> KinforgeResult<()> {
        self.protected_atomic(true, || self.db.delete_task(id))
    }

    pub fn list_tasks(&self) -> KinforgeResult<Vec<Task>> {
        self.db.list_tasks()
    }

    pub fn list_tasks_for_person(&self, person_id: &PersonId) -> KinforgeResult<Vec<Task>> {
        self.db.list_tasks_for_person(person_id)
    }

    /// Mark a task as Done and touch its updated timestamp.
    pub fn complete_task(&self, id: &TaskId) -> KinforgeResult<Task> {
        self.protected_atomic(true, || {
            let mut t = self.db.get_task(id)?;
            t.status = TaskStatus::Done;
            t.touch();
            self.db.update_task(&t)?;
            Ok(t)
        })
    }

    /// Resolve a task ID from a full UUID or unambiguous short prefix.
    pub fn resolve_task_id(&self, input: &str) -> KinforgeResult<TaskId> {
        if let Ok(id) = TaskId::from_str(input) {
            return Ok(id);
        }
        let all = self.db.list_tasks()?;
        let matches: Vec<_> = all
            .iter()
            .filter(|t| t.id.as_str().starts_with(input))
            .collect();
        match matches.len() {
            1 => Ok(matches[0].id.clone()),
            0 => Err(KinforgeError::NotFound {
                entity_type: "Task".to_string(),
                id: input.to_string(),
            }),
            _ => Err(KinforgeError::InvalidField {
                field: "task_id".to_string(),
                value: format!(
                    "prefix '{}' is ambiguous ({} matches)",
                    input,
                    matches.len()
                ),
            }),
        }
    }
}

// ── Backup ────────────────────────────────────────────────────────────────────

fn create_backup(
    config: &Config,
    db: Option<&Database>,
    independent: bool,
) -> KinforgeResult<std::path::PathBuf> {
    let dir = backup_dir_for(config)?;
    std::fs::create_dir_all(&dir)?;
    if !std::fs::symlink_metadata(&dir)?.file_type().is_dir() {
        return Err(KinforgeError::Validation(
            "Backup path must be a real directory".into(),
        ));
    }
    // Coordinate retention across concurrent processes using this database.
    let lock = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join(".backup.lock"))?;
    lock.try_lock().map_err(|e| {
        KinforgeError::Storage(format!("Backup already active or locking unavailable: {e}"))
    })?;
    let path = kinforge_storage::backup::new_snapshot_path(&dir);
    match db {
        Some(db) => db.snapshot(&path)?,
        None => kinforge_storage::backup::snapshot_file(&config.database_path, &path)?,
    }
    // Retain at least the new verified snapshot. Never prune legacy or unrelated files.
    let max = config.max_backups.max(1) as usize;
    prune_verified_backups(&dir, &path, max, kinforge_storage::backup::verify_snapshot)?;
    // Keep the primary retention lock until its independent copy finishes.
    // Otherwise another process could rotate away the source mid-copy.
    if independent {
        let primary = &path;
        if let Some(dir) = &config.secondary_backup_dir {
            std::fs::create_dir_all(dir)?;
            if !std::fs::symlink_metadata(dir)?.file_type().is_dir() {
                return Err(KinforgeError::Validation(
                    "Secondary backup must be a real directory".into(),
                ));
            }
            if std::fs::canonicalize(dir)? == std::fs::canonicalize(backup_dir_for(config)?)? {
                return Err(KinforgeError::Validation(
                    "Secondary backup must use a separate directory".into(),
                ));
            }
            // Copy the *same* verified snapshot to the independent location.
            // Use database-scoped subdirectory and ordinary retention there too.
            let name = config
                .database_path
                .file_name()
                .ok_or_else(|| KinforgeError::Validation("Database filename required".into()))?;
            // Independent local namespace also isolates restored copies on
            // different computers. Old unscoped folders are never pruned.
            let key = kinforge_storage::backup::backup_namespace(&backup_dir_for(config)?)?;
            let secondary = dir.join(name).join(key);
            std::fs::create_dir_all(&secondary)?;
            if !std::fs::symlink_metadata(&secondary)?.file_type().is_dir()
                || std::fs::canonicalize(&secondary)?
                    == std::fs::canonicalize(backup_dir_for(config)?)?
            {
                return Err(KinforgeError::Validation(
                    "Secondary backup must use a separate database directory".into(),
                ));
            }
            let lock = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(secondary.join(".backup.lock"))?;
            lock.try_lock()
                .map_err(|e| KinforgeError::Storage(format!("Secondary backup busy: {e}")))?;
            let destination = secondary.join(
                primary
                    .file_name()
                    .ok_or_else(|| KinforgeError::Storage("Snapshot filename missing".into()))?,
            );
            kinforge_storage::backup::restore_to_new_file(primary, &destination)?;
            let local = backup_dir_for(config)?;
            prune_verified_backups(&secondary, &destination, max, |candidate| {
                kinforge_storage::backup::verify_snapshot_via_local_copy(candidate, &local)
            })?;
        }
    }
    Ok(path)
}

/// Called under the retention lock, after the new snapshot has been verified.
/// If no rotation is possible, avoid reading every archived database (including
/// all its original documents) merely to leave every file untouched.
fn prune_verified_backups(
    dir: &std::path::Path,
    newest: &std::path::Path,
    max: usize,
    mut verify: impl FnMut(&std::path::Path) -> KinforgeResult<()>,
) -> KinforgeResult<()> {
    let entries = scan_backup_dir(dir)?;
    let max = max.max(1);
    let mut remaining = entries.len();
    if remaining <= max {
        return Ok(());
    }
    let mut retained = 1;
    for entry in entries {
        if remaining <= max {
            break;
        }
        if entry.path == newest {
            continue;
        }
        // Failed verification never permits deletion, and cannot satisfy
        // the minimum number of retained verified snapshots.
        if verify(&entry.path).is_ok() {
            if retained < max {
                retained += 1;
            } else {
                std::fs::remove_file(entry.path)?;
                remaining -= 1;
            }
        }
    }
    Ok(())
}

fn backup_dir_for(config: &Config) -> KinforgeResult<std::path::PathBuf> {
    let name = config
        .database_path
        .file_name()
        .ok_or_else(|| KinforgeError::Validation("Database must have a filename".into()))?;
    let parent = config
        .database_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    Ok(parent.join("backups").join(name))
}

fn scan_backup_dir(dir: &Path) -> KinforgeResult<Vec<BackupInfo>> {
    if !dir.try_exists()? {
        return Ok(vec![]);
    }
    let mut infos = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if !entry.file_type()?.is_file() || !kinforge_storage::backup::is_snapshot_name(&path) {
            continue;
        }
        let size_bytes = entry.metadata()?.len();
        let timestamp = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or_default()
            .to_string();
        infos.push(BackupInfo {
            path,
            size_bytes,
            timestamp,
        });
    }
    infos.sort_by(|a, b| b.timestamp.cmp(&a.timestamp));
    Ok(infos)
}

/// Immutable worker request. Contains no live SQLite connection or UI state.
pub struct BackupRequest {
    session: std::sync::Arc<()>,
    config: Config,
    token: (u64, i64),
}
pub struct BackupReceipt {
    session: std::sync::Arc<()>,
    config: Config,
    token: (u64, i64),
    pub path: std::path::PathBuf,
}
impl BackupRequest {
    pub fn execute(self) -> KinforgeResult<BackupReceipt> {
        let path = create_backup(&self.config, None, true)?;
        Ok(BackupReceipt {
            session: self.session,
            config: self.config,
            token: self.token,
            path,
        })
    }
}

impl Application {
    /// Capture the UI connection's change token before a worker takes its
    /// read-only snapshot. Edits during the copy require a subsequent backup.
    pub fn prepare_backup(&self, force: bool) -> KinforgeResult<Option<BackupRequest>> {
        if !self.db.is_file_backed() {
            return Ok(None);
        }
        let token = self.db.change_token()?;
        let previous = *self
            .last_backup_token
            .lock()
            .map_err(|_| KinforgeError::Storage("Backup state poisoned".into()))?;
        if !force && previous == Some(token) {
            return Ok(None);
        }
        Ok(Some(BackupRequest {
            session: self.backup_session.clone(),
            config: self.config.clone(),
            token,
        }))
    }

    /// Only a successful receipt for the same database and backup policy can
    /// acknowledge the captured token. Never acknowledge post-snapshot edits.
    pub fn accept_backup(&self, receipt: BackupReceipt) -> KinforgeResult<std::path::PathBuf> {
        if !std::sync::Arc::ptr_eq(&self.backup_session, &receipt.session)
            || self.config.database_path != receipt.config.database_path
            || self.config.secondary_backup_dir != receipt.config.secondary_backup_dir
            || self.config.max_backups != receipt.config.max_backups
        {
            return Err(KinforgeError::Validation(
                "Backup policy changed during copy; retry".into(),
            ));
        }
        *self
            .last_backup_token
            .lock()
            .map_err(|_| KinforgeError::Storage("Backup state poisoned".into()))? =
            Some(receipt.token);
        Ok(receipt.path)
    }

    /// Apply a successfully persisted policy without reopening the database.
    /// Invalidate previous backup acknowledgement if the destination or
    /// retention changes, so a new copy is required even for an idle tree.
    pub fn apply_backup_policy(&mut self, policy: &BackupPolicy) -> bool {
        let changed = self.config.secondary_backup_dir != policy.secondary_backup_dir
            || self.config.max_backups != policy.max_backups;
        policy.apply(&mut self.config);
        if changed {
            // Poisoning cannot be caused by ordinary use; conservatively
            // reset the inner value even if an earlier worker panicked.
            *self
                .last_backup_token
                .lock()
                .unwrap_or_else(|e| e.into_inner()) = None;
        }
        changed
    }

    /// Probe the actual namespaced secondary directory using the same
    /// no-overwrite publication primitive and locking as ordinary backups.
    /// Never rotate or remove any existing backup as part of settings review.
    pub fn validate_backup_policy(database: &Path, policy: &BackupPolicy) -> KinforgeResult<()> {
        use std::io::Write;
        let mut cfg = Config {
            database_path: database.to_path_buf(),
            ..Default::default()
        };
        policy.apply(&mut cfg);
        cfg.validate()?;
        let Some(dir) = &policy.secondary_backup_dir else {
            return Ok(());
        };
        if !dir.is_absolute() {
            return Err(KinforgeError::Validation(
                "Secondary backup directory must be an absolute path".into(),
            ));
        }
        let primary = backup_dir_for(&cfg)?;
        std::fs::create_dir_all(&primary)?;
        if !std::fs::symlink_metadata(&primary)?.file_type().is_dir() {
            return Err(KinforgeError::Validation(
                "Primary backup path must be a real directory".into(),
            ));
        }
        // Reject an existing ancestor/descendant alias before creating subdirectories.
        std::fs::create_dir_all(dir)?;
        if !std::fs::symlink_metadata(dir)?.file_type().is_dir() {
            return Err(KinforgeError::Validation(
                "Secondary backup path must be a real directory".into(),
            ));
        }
        let a = std::fs::canonicalize(&primary)?;
        let b = std::fs::canonicalize(dir)?;
        if a.starts_with(&b) || b.starts_with(&a) {
            return Err(KinforgeError::Validation(
                "Secondary directory must not overlap the primary backup or recovery tree".into(),
            ));
        }
        let name = database
            .file_name()
            .ok_or_else(|| KinforgeError::Validation("Database filename required".into()))?;
        let key = kinforge_storage::backup::backup_namespace(&primary)?;
        let secondary = dir.join(name).join(key);
        std::fs::create_dir_all(&secondary)?;
        if !std::fs::symlink_metadata(&secondary)?.file_type().is_dir() {
            return Err(KinforgeError::Validation(
                "Secondary database directory must be a real directory".into(),
            ));
        }
        let resolved = std::fs::canonicalize(&secondary)?;
        if resolved.starts_with(&a) || a.starts_with(&resolved) || !resolved.starts_with(&b) {
            return Err(KinforgeError::Validation(
                "Secondary database directory overlaps protected storage or escapes its root"
                    .into(),
            ));
        }
        let lock = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(secondary.join(".backup.lock"))?;
        lock.try_lock()
            .map_err(|e| KinforgeError::Storage(format!("Secondary backup busy: {e}")))?;
        let path = kinforge_storage::backup::new_snapshot_path(&secondary).with_extension("probe");
        let bytes = b"Kinforge backup destination verification";
        kinforge_storage::backup::publish_new_file(&path, |f| {
            f.write_all(bytes)?;
            Ok(())
        })?;
        let read = std::fs::read(&path);
        let removed = std::fs::remove_file(&path);
        if read? != bytes {
            return Err(KinforgeError::Storage(
                "Secondary destination readback did not match".into(),
            ));
        }
        removed?;
        Ok(())
    }

    /// Durable pre-destructive snapshots are not subject to ordinary backup rotation.
    pub fn recovery_directory(&self) -> KinforgeResult<std::path::PathBuf> {
        Ok(backup_dir_for(&self.config)?.join("recovery"))
    }

    fn recovery_snapshot(&self) -> KinforgeResult<()> {
        if self.db.is_file_backed() {
            kinforge_storage::recovery::capture(
                &self.config.database_path,
                &self.recovery_directory()?,
            )?;
        }
        Ok(())
    }

    fn protected_atomic<T>(
        &self,
        changed: bool,
        operation: impl FnOnce() -> KinforgeResult<T>,
    ) -> KinforgeResult<T> {
        self.db.write_reserved(|| {
            if changed {
                self.recovery_snapshot()?;
            }
            operation()
        })
    }

    /// Create a manual snapshot and return its exact path.
    pub fn backup_now(&self) -> KinforgeResult<std::path::PathBuf> {
        if !self.db.is_file_backed() {
            return Err(KinforgeError::Validation(
                "In-memory database has no configured backup location".into(),
            ));
        }
        // Capture the token before the copy. Concurrent changes during the
        // snapshot remain eligible for another automatic backup.
        let token = self.db.change_token()?;
        let primary = create_backup(&self.config, Some(&self.db), true)?;
        *self
            .last_backup_token
            .lock()
            .map_err(|_| KinforgeError::Storage("Backup state poisoned".into()))? = Some(token);
        Ok(primary)
    }

    /// No duplicate snapshots on idle timer ticks. A failed backup leaves the
    /// previous token unchanged, so the next check retries it.
    pub fn backup_if_changed(&self) -> KinforgeResult<Option<std::path::PathBuf>> {
        if !self.db.is_file_backed() {
            return Ok(None);
        }
        let token = self.db.change_token()?;
        let previous = *self
            .last_backup_token
            .lock()
            .map_err(|_| KinforgeError::Storage("Backup state poisoned".into()))?;
        if previous == Some(token) {
            return Ok(None);
        }
        self.backup_now().map(Some)
    }

    /// Recovery snapshots are never silently pruned. Display their real size.
    pub fn recovery_usage(&self) -> KinforgeResult<(usize, u64)> {
        let usage = self.recovery_details()?;
        Ok((usage.points.len(), usage.stored_bytes))
    }

    pub fn recovery_details(&self) -> KinforgeResult<kinforge_storage::recovery::RecoveryUsage> {
        kinforge_storage::recovery::usage(&self.recovery_directory()?)
    }

    pub fn collect_recovery_orphans(&self) -> KinforgeResult<(usize, u64)> {
        kinforge_storage::recovery::collect_orphans(&self.recovery_directory()?)
    }

    /// Directory containing this database's snapshots (legacy backups remain untouched).
    pub fn backup_directory(&self) -> KinforgeResult<std::path::PathBuf> {
        backup_dir_for(&self.config)
    }

    /// Write a verified standalone database snapshot to a user-selected new path.
    pub fn backup_to(&self, destination: &Path) -> KinforgeResult<()> {
        self.db.snapshot(destination)
    }

    /// Import GEDCOM only after obtaining a recovery snapshot for a file-backed DB.
    pub fn import_gedcom(
        &self,
        content: &str,
    ) -> KinforgeResult<kinforge_import_export::ImportStats> {
        if self.db.is_file_backed() {
            self.backup_now()?;
        }
        self.protected_atomic(true, || {
            kinforge_import_export::import_gedcom(content, &self.db)
        })
    }

    /// Import JSON only after obtaining a recovery snapshot for a file-backed DB.
    pub fn import_json<R: std::io::Read>(
        &self,
        reader: &mut R,
    ) -> KinforgeResult<kinforge_import_export::ImportStats> {
        if self.db.is_file_backed() {
            self.backup_now()?;
        }
        self.protected_atomic(true, || {
            kinforge_import_export::import_json(&self.db, reader)
        })
    }

    /// List verified-format snapshots scoped to this database filename.
    pub fn list_backups(&self) -> KinforgeResult<Vec<BackupInfo>> {
        scan_backup_dir(&backup_dir_for(&self.config)?)
    }

    /// Restore into an absent file, leaving the original and all backups intact.
    pub fn restore_backup_to(backup: &Path, destination: &Path) -> KinforgeResult<()> {
        kinforge_storage::backup::restore_to_new_file(backup, destination)
    }
}

#[cfg(test)]
mod backup_retention_efficiency_tests {
    use super::*;
    #[test]
    fn retention_skips_unnecessary_reads_but_verifies_every_pruned_candidate() {
        struct Temp(std::path::PathBuf);
        impl Drop for Temp {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let dir = Temp(std::env::temp_dir().join(format!("kf-retention-{}", PersonId::new())));
        std::fs::create_dir(&dir.0).unwrap();
        let paths: Vec<_> = (0..4)
            .map(|_| {
                let p = kinforge_storage::backup::new_snapshot_path(&dir.0);
                std::fs::write(&p, b"synthetic").unwrap();
                p
            })
            .collect();
        let entries = scan_backup_dir(&dir.0).unwrap();
        let newest = entries[0].path.clone();
        let invalid = entries[1].path.clone();
        let keep = entries[2].path.clone();
        let prune = entries[3].path.clone();
        let mut checked = Vec::new();
        prune_verified_backups(&dir.0, &newest, 4, |p| {
            checked.push(p.to_path_buf());
            Ok(())
        })
        .unwrap();
        assert!(checked.is_empty());
        assert!(paths.iter().all(|p| p.exists()));
        prune_verified_backups(&dir.0, &newest, 2, |p| {
            checked.push(p.to_path_buf());
            if p == invalid {
                Err(KinforgeError::Storage("invalid synthetic snapshot".into()))
            } else {
                Ok(())
            }
        })
        .unwrap();
        assert_eq!(checked, vec![invalid.clone(), keep.clone(), prune.clone()]);
        assert!(newest.exists() && invalid.exists() && keep.exists());
        assert!(!prune.exists());
        assert_eq!(scan_backup_dir(&dir.0).unwrap().len(), 3);
    }
}
