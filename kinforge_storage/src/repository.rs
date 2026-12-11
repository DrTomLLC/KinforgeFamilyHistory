use std::path::Path;

use kinforge_core::{models::*, KinforgeError, KinforgeResult};
use rusqlite::{params, Connection, OptionalExtension};
use uuid::Uuid;

use crate::migrations::run_migrations;

/// Column tuple returned by relationship SQL queries.
type RelRow = (String, String, String, String, Option<String>);

/// A single result from a full-text search.
#[derive(Debug, Clone)]
pub struct FtsResult {
    /// The entity class: "person", "event", "source", or "place"
    pub entity_type: String,
    /// UUID of the matching entity
    pub entity_id: String,
    /// Context snippet from the matching body text (raw, no highlight markers)
    pub snippet: String,
}

/// A relevance-ranked page of matching text fragments, not unique people.
/// Total and results refer to the same transactional index snapshot.
#[derive(Debug, Clone)]
pub struct FtsPage {
    pub total: u64,
    pub offset: u64,
    pub results: Vec<FtsResult>,
}

/// Exact review of duplicate locality records and all references to the removed ID.
#[derive(Debug, Clone, PartialEq)]
pub struct PlaceMergeReview {
    pub source: Place,
    pub target: Place,
    pub events: Vec<Event>,
    pub children: Vec<Place>,
    pub jurisdictions: Vec<JurisdictionRecord>,
    pub locality_assertions: Vec<LocalityAssertion>,
    pub target_locality_assertions: Vec<LocalityAssertion>,
}

pub struct Database {
    conn: Connection,
}

impl Database {
    pub fn open<P: AsRef<Path>>(path: P) -> KinforgeResult<Self> {
        let conn = crate::open_file_connection(path.as_ref(), rusqlite::OpenFlags::default())
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;
        run_migrations(&conn).map_err(|e| KinforgeError::Storage(e.to_string()))?;
        Ok(Self { conn })
    }

    /// Keep a mandatory recovery barrier inside the migration writer reservation.
    /// The callback must not attempt to write to the live database.
    pub fn open_with_migration_guard<P: AsRef<Path>>(
        path: P,
        guard: impl FnOnce(i64) -> KinforgeResult<()>,
    ) -> KinforgeResult<Self> {
        let conn = crate::open_file_connection(path.as_ref(), rusqlite::OpenFlags::default())
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;
        Self::migrate_connection(conn, guard)
    }

    /// Existing-only startup: the SQLite connection cannot create a missing file.
    /// Uninitialized or unrelated databases are not eligible for migration.
    pub fn open_existing_with_migration_guard<P: AsRef<Path>>(
        path: P,
        guard: impl FnOnce(i64) -> KinforgeResult<()>,
    ) -> KinforgeResult<Self> {
        use rusqlite::OpenFlags;
        let conn = crate::open_file_connection(
            path.as_ref(),
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .map_err(|e| KinforgeError::Storage(e.to_string()))?;
        let version = crate::migrations::schema_version(&conn)
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;
        if !(1..=crate::migrations::CURRENT_SCHEMA_VERSION).contains(&version) {
            return Err(KinforgeError::Validation(format!(
                "Not a supported initialized Kinforge library (schema {version})"
            )));
        }
        if version == crate::migrations::CURRENT_SCHEMA_VERSION {
            return Self::finish_existing_connection(conn, false);
        }
        let migrated = Self::migrate_connection(conn, |actual| {
            if actual < 1 {
                return Err(KinforgeError::Validation(
                    "Library schema changed before migration; reopen and review".into(),
                ));
            }
            guard(actual)
        })?;
        Self::finish_existing_connection(migrated.conn, false)
    }

    fn migrate_connection(
        conn: Connection,
        guard: impl FnOnce(i64) -> KinforgeResult<()>,
    ) -> KinforgeResult<Self> {
        let mut guard_error = None;
        let result = crate::migrations::run_migrations_guarded(&conn, |version| {
            guard(version).map_err(|e| {
                guard_error = Some(e);
                rusqlite::Error::InvalidQuery
            })
        });
        if let Some(error) = guard_error {
            return Err(error);
        }
        result.map_err(|e| KinforgeError::Storage(e.to_string()))?;
        Ok(Self { conn })
    }

    /// Switch to an already initialized library without creating or migrating
    /// a file. Older libraries require the explicit protected startup workflow.
    pub fn open_existing_current<P: AsRef<Path>>(path: P) -> KinforgeResult<Self> {
        Self::open_existing_with_access(path.as_ref(), false)
    }

    /// Inspect an existing current-schema library without write access,
    /// creation, migration, repair, or a journal-mode transition.
    pub fn open_existing_read_only<P: AsRef<Path>>(path: P) -> KinforgeResult<Self> {
        Self::open_existing_with_access(path.as_ref(), true)
    }

    fn open_existing_with_access(path: &Path, read_only: bool) -> KinforgeResult<Self> {
        use rusqlite::OpenFlags;
        let access = if read_only {
            OpenFlags::SQLITE_OPEN_READ_ONLY
        } else {
            OpenFlags::SQLITE_OPEN_READ_WRITE
        };
        let conn = crate::open_file_connection(path, access | OpenFlags::SQLITE_OPEN_NO_MUTEX)
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;
        Self::finish_existing_connection(conn, read_only)
    }

    fn finish_existing_connection(conn: Connection, read_only: bool) -> KinforgeResult<Self> {
        let version = crate::migrations::schema_version(&conn)
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;
        if version != crate::migrations::CURRENT_SCHEMA_VERSION {
            return Err(KinforgeError::Validation(format!(
                "Not a current Kinforge library (schema {version}); use the protected startup opener for a supported older library"
            )));
        }
        // Reject incomplete or unrelated databases before enabling writes.
        for table in [
            "people",
            "person_names",
            "relationships",
            "events",
            "sources",
            "archival_repositories",
            "repository_holdings",
            "citations",
            "person_groups",
            "person_group_members",
            "places",
            "media",
            "media_links",
            "managed_originals",
            "research_tasks",
            "evidence_claims",
            "research_cases",
            "jurisdictions",
            "locality_assertions",
            "fts_index",
            "fts_state",
        ] {
            let found: bool = conn
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1)",
                    params![table],
                    |row| row.get(0),
                )
                .map_err(|e| KinforgeError::Storage(e.to_string()))?;
            if !found {
                return Err(KinforgeError::Validation(format!(
                    "Library is missing required table {table}"
                )));
            }
        }
        let required_triggers = [
            "protect_joint_event_person",
            "relationship_no_self_insert",
            "relationship_no_self_update",
            "relationship_no_cycle_insert",
            "relationship_no_cycle_update",
            "place_no_cycle_insert",
            "place_no_cycle_update",
        ];
        let mut triggers = required_triggers
            .into_iter()
            .map(str::to_owned)
            .collect::<Vec<_>>();
        for table in ["people", "person_names", "events", "sources", "places"] {
            for operation in ["INSERT", "UPDATE", "DELETE"] {
                triggers.push(format!("fts_dirty_{table}_{operation}"));
            }
        }
        for trigger in triggers {
            let found: bool = conn
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='trigger' AND name=?1)",
                    params![trigger],
                    |row| row.get(0),
                )
                .map_err(|e| KinforgeError::Storage(e.to_string()))?;
            if !found {
                return Err(KinforgeError::Validation(format!(
                    "Library is missing required protection trigger {trigger}"
                )));
            }
        }
        for (table, index, column) in [
            ("events", "idx_events_place", "place_id"),
            ("places", "idx_places_parent", "parent_id"),
            ("places", "idx_places_name", "name"),
            (
                "locality_assertions",
                "idx_locality_assertions_place",
                "place_id",
            ),
            ("sources", "idx_sources_repository", "repository_id"),
            (
                "repository_holdings",
                "idx_holdings_repository",
                "repository_id",
            ),
        ] {
            let valid: bool = conn
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM pragma_index_list(?1) WHERE name=?2 AND partial=0)
                  AND (SELECT COUNT(*) FROM pragma_index_info(?2))=1
                  AND EXISTS(SELECT 1 FROM pragma_index_info(?2) WHERE seqno=0 AND name=?3)",
                    params![table, index, column],
                    |row| row.get(0),
                )
                .map_err(|e| KinforgeError::Storage(e.to_string()))?;
            if !valid {
                return Err(KinforgeError::Validation(format!(
                    "Library is missing or has a damaged locality index {index}"
                )));
            }
        }
        let valid_locality_fk: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_foreign_key_list('locality_assertions') WHERE [table]='places' AND [from]='place_id' AND [to]='id' AND on_delete='RESTRICT')",
            [], |row| row.get(0),
        ).map_err(|e| KinforgeError::Storage(e.to_string()))?;
        if !valid_locality_fk {
            return Err(KinforgeError::Validation(
                "Library is missing locality assertion link protection".into(),
            ));
        }
        let valid_repository_fk: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_foreign_key_list('sources') WHERE [table]='archival_repositories' AND [from]='repository_id' AND [to]='id' AND on_delete='RESTRICT')",
            [], |row| row.get(0),
        ).map_err(|e| KinforgeError::Storage(e.to_string()))?;
        if !valid_repository_fk {
            return Err(KinforgeError::Validation(
                "Library is missing archival repository link protection".into(),
            ));
        }
        let valid_holding_fks: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_foreign_key_list('repository_holdings') WHERE [table]='archival_repositories' AND [from]='repository_id' AND [to]='id' AND on_delete='RESTRICT') AND EXISTS(SELECT 1 FROM pragma_foreign_key_list('repository_holdings') WHERE [table]='sources' AND [from]='source_id' AND [to]='id' AND on_delete='CASCADE')",
            [], |row| row.get(0),
        ).map_err(|e| KinforgeError::Storage(e.to_string()))?;
        if !valid_holding_fks {
            return Err(KinforgeError::Validation(
                "Library is missing repository holding link protection".into(),
            ));
        }
        let valid_index_state: bool = conn.query_row(
            "SELECT COUNT(*)=1 AND COALESCE(MIN(id)=1 AND MIN(dirty) IN (0,1),0) FROM fts_state",
            [], |row| row.get(0)
        ).map_err(|e| KinforgeError::Storage(e.to_string()))?;
        if !valid_index_state {
            return Err(KinforgeError::Validation(
                "Library index state is invalid".into(),
            ));
        }
        {
            let mut stmt = conn
                .prepare("PRAGMA foreign_key_check")
                .map_err(|e| KinforgeError::Storage(e.to_string()))?;
            if stmt
                .exists([])
                .map_err(|e| KinforgeError::Storage(e.to_string()))?
            {
                return Err(KinforgeError::Validation(
                    "Library contains foreign key violations".into(),
                ));
            }
        }
        conn.execute_batch(if read_only {
            "PRAGMA query_only = ON; PRAGMA foreign_keys = ON;"
        } else {
            "PRAGMA journal_mode = WAL; PRAGMA foreign_keys = ON;"
        })
        .map_err(|e| KinforgeError::Storage(e.to_string()))?;
        Ok(Self { conn })
    }

    pub fn open_in_memory() -> KinforgeResult<Self> {
        let conn =
            Connection::open_in_memory().map_err(|e| KinforgeError::Storage(e.to_string()))?;
        run_migrations(&conn).map_err(|e| KinforgeError::Storage(e.to_string()))?;
        Ok(Self { conn })
    }

    // User collections are independent of genealogical relationships.
    pub fn insert_person_group(&self, group: &PersonGroup) -> KinforgeResult<()> {
        if group.is_bookmarks() && group.name != "Bookmarks" {
            return Err(KinforgeError::Validation(
                "Reserved bookmark collection must be named Bookmarks".into(),
            ));
        }

        if group.name.trim().is_empty() || group.name != group.name.trim() {
            return Err(KinforgeError::Validation(
                "Group name must be nonempty and trimmed".into(),
            ));
        }
        let unique: std::collections::HashSet<_> = group.members.iter().collect();
        if unique.len() != group.members.len() {
            return Err(KinforgeError::Validation("Duplicate group member".into()));
        }
        self.atomic(|| {
            self.conn
                .execute(
                    "INSERT INTO person_groups(id,name) VALUES (?1,?2)",
                    params![group.id.as_str(), group.name.trim()],
                )
                .map_err(|e| KinforgeError::Storage(e.to_string()))?;
            for id in &group.members {
                self.set_person_group_member(&group.id, id, true)?;
            }
            Ok(())
        })
    }

    /// Create the dedicated collection only when first adding a bookmark.
    pub fn set_person_bookmark(&self, person: &PersonId, bookmarked: bool) -> KinforgeResult<()> {
        self.atomic(|| {
            self.get_person(person)?;
            let id = PersonGroup::bookmarks_id();
            let name: Option<String> = self
                .conn
                .query_row(
                    "SELECT name FROM person_groups WHERE id=?1",
                    params![id.as_str()],
                    |row| row.get(0),
                )
                .optional()
                .map_err(|e| KinforgeError::Storage(e.to_string()))?;
            match name {
                Some(name) if name != "Bookmarks" => {
                    return Err(KinforgeError::Validation(
                        "Invalid reserved bookmark collection; review library".into(),
                    ))
                }
                None if !bookmarked => return Ok(()),
                None => {
                    self.insert_person_group(&PersonGroup {
                        id: id.clone(),
                        name: "Bookmarks".into(),
                        members: Vec::new(),
                    })?;
                }
                _ => {}
            }
            self.set_person_group_member(&id, person, bookmarked)
        })
    }

    pub fn list_person_groups(&self) -> KinforgeResult<Vec<PersonGroup>> {
        self.atomic(|| {
            let storage = |e: rusqlite::Error| KinforgeError::Storage(e.to_string());
            let mut stmt = self.conn.prepare("SELECT id,name FROM person_groups ORDER BY name COLLATE NOCASE,id").map_err(storage)?;
            let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))).map_err(storage)?;
            let mut groups = Vec::new();
            let mut members = self.conn.prepare("SELECT person_id FROM person_group_members WHERE group_id=?1 ORDER BY person_id").map_err(storage)?;
            for row in rows {
                let (id,name) = row.map_err(storage)?;
                let id = PersonGroupId::from_str(&id).map_err(|e| KinforgeError::Storage(e.to_string()))?;
                let ids = members.query_map(params![id.as_str()], |r| r.get::<_,String>(0)).map_err(storage)?;
                let ids = ids.map(|r| PersonId::from_str(&r.map_err(storage)?).map_err(|e| KinforgeError::Storage(e.to_string()))).collect::<KinforgeResult<Vec<_>>>()?;
                groups.push(PersonGroup { id, name, members: ids });
            }
            Ok(groups)
        })
    }

    pub fn set_person_group_member(
        &self,
        group: &PersonGroupId,
        person: &PersonId,
        member: bool,
    ) -> KinforgeResult<()> {
        self.atomic(|| {
            let storage = |e: rusqlite::Error| KinforgeError::Storage(e.to_string());
            let exists: bool = self.conn.query_row("SELECT EXISTS(SELECT 1 FROM person_groups WHERE id=?1)", params![group.as_str()], |r| r.get(0)).map_err(storage)?;
            if !exists { return Err(KinforgeError::Validation("Group no longer exists".into())); }
            self.get_person(person)?;
            let sql = if member { "INSERT INTO person_group_members(group_id,person_id) VALUES (?1,?2) ON CONFLICT(group_id,person_id) DO NOTHING" }
                else { "DELETE FROM person_group_members WHERE group_id=?1 AND person_id=?2" };
            self.conn.execute(sql, params![group.as_str(),person.as_str()]).map_err(storage)?;
            Ok(())
        })
    }

    /// Explicitly rename a collection without changing its members.
    pub fn rename_person_group(&self, id: &PersonGroupId, name: &str) -> KinforgeResult<()> {
        if id == &PersonGroup::bookmarks_id() {
            return Err(KinforgeError::Validation(
                "The dedicated bookmark collection cannot be renamed".into(),
            ));
        }

        let name = name.trim();
        if name.is_empty() {
            return Err(KinforgeError::Validation("Group name is required".into()));
        }
        let changed = self
            .conn
            .execute(
                "UPDATE person_groups SET name=?1 WHERE id=?2",
                params![name, id.as_str()],
            )
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;
        if changed != 1 {
            return Err(KinforgeError::Validation("Group no longer exists".into()));
        }
        Ok(())
    }

    /// Removal is intentionally limited to empty groups. Existing group
    /// memberships must be explicitly removed, not cascaded silently.
    pub fn delete_empty_person_group(&self, id: &PersonGroupId) -> KinforgeResult<()> {
        if id == &PersonGroup::bookmarks_id() {
            return Err(KinforgeError::Validation(
                "The dedicated bookmark collection cannot be deleted".into(),
            ));
        }

        let changed = self
            .conn
            .execute(
                "DELETE FROM person_groups WHERE id=?1",
                params![id.as_str()],
            )
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;
        if changed != 1 {
            return Err(KinforgeError::Validation("Group no longer exists".into()));
        }
        Ok(())
    }

    // ── People ───────────────────────────────────────────────────────────────

    /// Run an atomic operation; savepoints permit nested repository writes.
    pub fn atomic<T>(&self, operation: impl FnOnce() -> KinforgeResult<T>) -> KinforgeResult<T> {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let name = format!("kf_{}", NEXT.fetch_add(1, Ordering::Relaxed));
        let storage = |e: rusqlite::Error| KinforgeError::Storage(e.to_string());
        self.conn
            .execute_batch(&format!("SAVEPOINT {name}"))
            .map_err(storage)?;
        struct Rollback<'a> {
            conn: &'a Connection,
            name: String,
            active: bool,
        }
        impl Drop for Rollback<'_> {
            fn drop(&mut self) {
                if self.active {
                    let _ = self.conn.execute_batch(&format!(
                        "ROLLBACK TO {}; RELEASE {}",
                        self.name, self.name
                    ));
                }
            }
        }
        let mut guard = Rollback {
            conn: &self.conn,
            name,
            active: true,
        };
        let value = operation()?;
        self.conn
            .execute_batch(&format!("RELEASE {}", guard.name))
            .map_err(storage)?;
        guard.active = false;
        Ok(value)
    }

    /// Reserve the writer while an independent read connection snapshots
    /// the committed preimage, then commit the protected mutation atomically.
    pub fn write_reserved<T>(
        &self,
        operation: impl FnOnce() -> KinforgeResult<T>,
    ) -> KinforgeResult<T> {
        if !self.conn.is_autocommit() {
            return Err(KinforgeError::Validation(
                "Recovery operation requires an outer transaction".into(),
            ));
        }
        self.conn
            .execute_batch("BEGIN IMMEDIATE")
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;
        struct Rollback<'a>(&'a Connection, bool);
        impl Drop for Rollback<'_> {
            fn drop(&mut self) {
                if self.1 {
                    let _ = self.0.execute_batch("ROLLBACK");
                }
            }
        }
        let mut guard = Rollback(&self.conn, true);
        let result = operation()?;
        self.conn
            .execute_batch("COMMIT")
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;
        guard.1 = false;
        Ok(result)
    }

    pub fn is_file_backed(&self) -> bool {
        self.conn
            .path()
            .is_some_and(|p| !p.is_empty() && p != ":memory:")
    }

    /// Connection-local change counter plus changes made by other connections.
    /// Never persist or compare across distinct connections.
    pub fn change_token(&self) -> KinforgeResult<(u64, i64)> {
        let external = self
            .conn
            .query_row("PRAGMA data_version", [], |r| r.get::<_, i64>(0))
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;
        let local = self
            .conn
            .query_row("SELECT total_changes()", [], |r| r.get::<_, i64>(0))
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;
        Ok((
            u64::try_from(local).map_err(|e| KinforgeError::Storage(e.to_string()))?,
            external,
        ))
    }

    /// Create a verified standalone snapshot without replacing an existing file.
    pub fn snapshot(&self, destination: &Path) -> KinforgeResult<()> {
        crate::backup::snapshot_connection(&self.conn, destination)
    }

    pub fn insert_person(&self, person: &Person) -> KinforgeResult<()> {
        kinforge_core::validation::validate_person(person)?;
        self.atomic(|| self.insert_person_inner(person))
    }

    fn insert_person_inner(&self, person: &Person) -> KinforgeResult<()> {
        self.conn
            .execute(
                "INSERT INTO people (id, sex, notes) VALUES (?1, ?2, ?3)",
                params![person.id.as_str(), person.sex.to_string(), person.notes,],
            )
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;

        self.replace_person_names(&person.id, &person.names)?;
        Ok(())
    }

    pub fn update_person(&self, person: &Person) -> KinforgeResult<()> {
        kinforge_core::validation::validate_person(person)?;
        self.atomic(|| self.update_person_inner(person))
    }

    fn update_person_inner(&self, person: &Person) -> KinforgeResult<()> {
        let affected = self
            .conn
            .execute(
                "UPDATE people SET sex = ?2, notes = ?3 WHERE id = ?1",
                params![person.id.as_str(), person.sex.to_string(), person.notes,],
            )
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;

        if affected == 0 {
            return Err(KinforgeError::NotFound {
                entity_type: "Person".to_string(),
                id: person.id.as_str(),
            });
        }
        self.replace_person_names(&person.id, &person.names)?;
        Ok(())
    }

    fn replace_person_names(
        &self,
        person_id: &PersonId,
        names: &[PersonName],
    ) -> KinforgeResult<()> {
        self.conn
            .execute(
                "DELETE FROM person_names WHERE person_id = ?1",
                params![person_id.as_str()],
            )
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;

        for (i, name) in names.iter().enumerate() {
            self.conn
                .execute(
                    "INSERT INTO person_names (id, person_id, name_type, given, surname, prefix, suffix, sort_order)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                    params![
                        Uuid::new_v4().to_string(),
                        person_id.as_str(),
                        name.name_type.to_string(),
                        name.given,
                        name.surname,
                        name.prefix,
                        name.suffix,
                        i as i64,
                    ],
                )
                .map_err(|e| KinforgeError::Storage(e.to_string()))?;
        }
        Ok(())
    }

    pub fn get_person(&self, id: &PersonId) -> KinforgeResult<Person> {
        let row = self
            .conn
            .query_row(
                "SELECT id, sex, notes FROM people WHERE id = ?1",
                params![id.as_str()],
                |row| {
                    let id_str: String = row.get(0)?;
                    let sex_str: String = row.get(1)?;
                    let notes: Option<String> = row.get(2)?;
                    Ok((id_str, sex_str, notes))
                },
            )
            .map_err(|e| match e {
                rusqlite::Error::QueryReturnedNoRows => KinforgeError::NotFound {
                    entity_type: "Person".to_string(),
                    id: id.as_str(),
                },
                other => KinforgeError::Storage(other.to_string()),
            })?;

        let person_id =
            PersonId::from_str(&row.0).map_err(|e| KinforgeError::Storage(e.to_string()))?;
        let sex: Sex = row
            .1
            .parse::<Sex>()
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;
        let names = self.get_names_for_person(&person_id)?;

        Ok(Person {
            id: person_id,
            names,
            sex,
            notes: row.2,
        })
    }

    fn get_names_for_person(&self, person_id: &PersonId) -> KinforgeResult<Vec<PersonName>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT name_type, given, surname, prefix, suffix
                 FROM person_names WHERE person_id = ?1 ORDER BY sort_order",
            )
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;

        let names = stmt
            .query_map(params![person_id.as_str()], |row| {
                let name_type_str: String = row.get(0)?;
                Ok(PersonName {
                    name_type: name_type_str
                        .parse::<NameType>()
                        .map_err(|e| invalid_column(0, e))?,
                    given: row.get(1)?,
                    surname: row.get(2)?,
                    prefix: row.get(3)?,
                    suffix: row.get(4)?,
                })
            })
            .map_err(|e| KinforgeError::Storage(e.to_string()))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;

        Ok(names)
    }

    /// Hydrate the ordered library in one query, preserving unnamed people and
    /// every name variant. Avoid the previous two additional queries per person.
    pub fn list_people(&self) -> KinforgeResult<Vec<Person>> {
        self.hydrate_people(None)
    }

    /// A bounded set of matching IDs may use the same joined hydration.
    /// IDs are supplied in insertion order; each batch preserves that order.
    fn hydrate_people(&self, ids: Option<&[String]>) -> KinforgeResult<Vec<Person>> {
        let storage = |e: rusqlite::Error| KinforgeError::Storage(e.to_string());
        let filter = match ids {
            Some([]) => return Ok(Vec::new()),
            Some(ids) => format!(" WHERE p.id IN ({})", vec!["?"; ids.len()].join(",")),
            None => String::new(),
        };
        let sql = format!(
            "SELECT p.id, p.sex, p.notes, n.name_type, n.given, n.surname, n.prefix, n.suffix
             FROM people p LEFT JOIN person_names n ON n.person_id = p.id
             {filter} ORDER BY p.rowid, n.sort_order, n.rowid"
        );
        let mut stmt = self.conn.prepare_cached(&sql).map_err(storage)?;
        let mut rows = stmt
            .query(rusqlite::params_from_iter(ids.unwrap_or_default().iter()))
            .map_err(storage)?;
        let mut people: Vec<Person> = Vec::new();
        let mut previous = String::new();
        while let Some(row) = rows.next().map_err(storage)? {
            let id: String = row.get(0).map_err(storage)?;
            if people.is_empty() || id != previous {
                let person_id =
                    PersonId::from_str(&id).map_err(|e| KinforgeError::Storage(e.to_string()))?;
                let sex: String = row.get(1).map_err(storage)?;
                people.push(Person {
                    id: person_id,
                    sex: sex
                        .parse::<Sex>()
                        .map_err(|e| KinforgeError::Storage(e.to_string()))?,
                    notes: row.get(2).map_err(storage)?,
                    names: Vec::new(),
                });
                previous = id;
            }
            let kind: Option<String> = row.get(3).map_err(storage)?;
            if let Some(kind) = kind {
                let name = PersonName {
                    name_type: kind
                        .parse::<NameType>()
                        .map_err(|e| KinforgeError::Storage(e.to_string()))?,
                    given: row.get(4).map_err(storage)?,
                    surname: row.get(5).map_err(storage)?,
                    prefix: row.get(6).map_err(storage)?,
                    suffix: row.get(7).map_err(storage)?,
                };
                people
                    .last_mut()
                    .expect("person initialized for row")
                    .names
                    .push(name);
            }
        }
        Ok(people)
    }

    /// Search literal name terms within a single recorded name variant.
    /// Scan only the name columns, then hydrate matching people. SQLite LOWER
    /// is ASCII-only by default; use Rust's Unicode lowercase instead.
    pub fn search_people(&self, query: &str) -> KinforgeResult<Vec<Person>> {
        let search = RecordedNameSearch::new(query);
        if search.is_empty() {
            return self.list_people();
        }
        // A read savepoint keeps name matching and person hydration on the
        // same committed snapshot even if another connection edits names.
        self.atomic(|| self.search_recorded_names(&search))
    }

    fn search_recorded_names(&self, search: &RecordedNameSearch) -> KinforgeResult<Vec<Person>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT p.id, n.prefix, n.given, n.surname, n.suffix FROM people p
                 JOIN person_names n ON n.person_id = p.id
                 ORDER BY p.rowid, n.sort_order",
            )
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;

        let rows = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    [
                        row.get::<_, Option<String>>(1)?,
                        row.get::<_, Option<String>>(2)?,
                        row.get::<_, Option<String>>(3)?,
                        row.get::<_, Option<String>>(4)?,
                    ],
                ))
            })
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;
        let mut ids = Vec::new();
        for row in rows {
            let (id, parts) = row.map_err(|e| KinforgeError::Storage(e.to_string()))?;
            if ids.last() != Some(&id)
                && search.matches_parts(parts.each_ref().map(Option::as_deref))
            {
                ids.push(id);
            }
        }

        // Stay below SQLite's historical 999 bind-variable limit. This is a
        // batch size, never a result limit; every matched ID is hydrated.
        let mut people = Vec::with_capacity(ids.len());
        for batch in ids.chunks(512) {
            people.extend(self.hydrate_people(Some(batch))?);
        }
        Ok(people)
    }

    pub fn person_count(&self) -> KinforgeResult<u64> {
        self.conn
            .query_row("SELECT COUNT(*) FROM people", [], |r| r.get::<_, i64>(0))
            .map(|n| n as u64)
            .map_err(|e| KinforgeError::Storage(e.to_string()))
    }

    pub fn delete_person(&self, id: &PersonId) -> KinforgeResult<()> {
        self.atomic(|| {
            let grouped: bool = self.conn.query_row("SELECT EXISTS(SELECT 1 FROM person_group_members WHERE person_id=?1)", params![id.as_str()], |r| r.get(0)).map_err(|e| KinforgeError::Storage(e.to_string()))?;
            if grouped {
                return Err(KinforgeError::Validation("Remove this person from their saved groups before deleting or merging the record".into()));
            }

            self.conn.execute("DELETE FROM media_links WHERE entity_type='Event' AND entity_id IN (SELECT id FROM events WHERE person_id=?1)", params![id.as_str()]).map_err(|e| KinforgeError::Storage(e.to_string()))?;
            self.conn.execute("DELETE FROM media_links WHERE entity_type='Person' AND entity_id=?1", params![id.as_str()]).map_err(|e| KinforgeError::Storage(e.to_string()))?;
        let affected = self
            .conn
            .execute("DELETE FROM people WHERE id = ?1", params![id.as_str()])
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;
        if affected == 0 {
            return Err(KinforgeError::NotFound {
                entity_type: "Person".to_string(),
                id: id.as_str(),
            });
        }
        Ok(())        })
    }

    /// Resolve a UUID prefix to a full Person.  Accepts any unambiguous leading
    /// substring of a UUID (e.g. `"abc123"` or `"abc123-45"`).
    pub fn find_person_by_id_prefix(&self, prefix: &str) -> KinforgeResult<Person> {
        let matches = self.ids_matching_prefix("people", prefix)?;
        self.resolve_prefix_match("Person", prefix, matches, |s| {
            let pid = PersonId::from_str(s).map_err(|e| KinforgeError::Storage(e.to_string()))?;
            self.get_person(&pid)
        })
    }

    /// Resolve a UUID prefix to a full Event.
    pub fn find_event_by_id_prefix(&self, prefix: &str) -> KinforgeResult<Event> {
        let matches = self.ids_matching_prefix("events", prefix)?;
        self.resolve_prefix_match("Event", prefix, matches, |s| {
            let eid = EventId::from_str(s).map_err(|e| KinforgeError::Storage(e.to_string()))?;
            self.get_event(&eid)
        })
    }

    /// Resolve a UUID prefix to a full Place.
    pub fn find_place_by_id_prefix(&self, prefix: &str) -> KinforgeResult<Place> {
        let matches = self.ids_matching_prefix("places", prefix)?;
        self.resolve_prefix_match("Place", prefix, matches, |s| {
            let pid = PlaceId::from_str(s).map_err(|e| KinforgeError::Storage(e.to_string()))?;
            self.get_place(&pid)
        })
    }

    /// Resolve a UUID prefix to a full Relationship.
    pub fn find_relationship_by_id_prefix(&self, prefix: &str) -> KinforgeResult<Relationship> {
        let matches = self.ids_matching_prefix("relationships", prefix)?;
        self.resolve_prefix_match("Relationship", prefix, matches, |s| {
            let rid =
                RelationshipId::from_str(s).map_err(|e| KinforgeError::Storage(e.to_string()))?;
            self.get_relationship(&rid)
        })
    }

    /// Resolve a UUID prefix to a full Source.
    pub fn find_source_by_id_prefix(&self, prefix: &str) -> KinforgeResult<Source> {
        let matches = self.ids_matching_prefix("sources", prefix)?;
        self.resolve_prefix_match("Source", prefix, matches, |s| {
            let sid = SourceId::from_str(s).map_err(|e| KinforgeError::Storage(e.to_string()))?;
            self.get_source(&sid)
        })
    }

    /// Resolve a UUID prefix to a full Citation.
    pub fn find_citation_by_id_prefix(&self, prefix: &str) -> KinforgeResult<Citation> {
        let matches = self.ids_matching_prefix("citations", prefix)?;
        self.resolve_prefix_match("Citation", prefix, matches, |s| {
            let cid = CitationId::from_str(s).map_err(|e| KinforgeError::Storage(e.to_string()))?;
            self.get_citation(&cid)
        })
    }

    // ── Internal prefix helpers ───────────────────────────────────────────────

    /// Return all IDs from `table` whose `id` column starts with `prefix`.
    /// Fetches at most 2 rows — enough to detect ambiguity without full scans.
    fn ids_matching_prefix(&self, table: &str, prefix: &str) -> KinforgeResult<Vec<String>> {
        // Table name is from our own code (not user input), safe to interpolate.
        let sql = format!("SELECT id FROM {} WHERE id LIKE ?1 LIMIT 2", table);
        let pattern = format!("{}%", prefix);
        let mut stmt = self
            .conn
            .prepare(&sql)
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;
        let ids: Vec<String> = stmt
            .query_map(params![pattern], |row| row.get(0))
            .map_err(|e| KinforgeError::Storage(e.to_string()))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;
        Ok(ids)
    }

    fn resolve_prefix_match<T, F>(
        &self,
        entity_type: &str,
        prefix: &str,
        matches: Vec<String>,
        fetch: F,
    ) -> KinforgeResult<T>
    where
        F: Fn(&str) -> KinforgeResult<T>,
    {
        match matches.len() {
            0 => Err(KinforgeError::NotFound {
                entity_type: entity_type.to_string(),
                id: prefix.to_string(),
            }),
            1 => fetch(&matches[0]),
            _ => Err(KinforgeError::InvalidField {
                field: "id".to_string(),
                value: format!(
                    "prefix '{}' is ambiguous — matches multiple {}s",
                    prefix, entity_type
                ),
            }),
        }
    }

    // ── Events ───────────────────────────────────────────────────────────────

    pub fn insert_event(&self, event: &Event) -> KinforgeResult<()> {
        kinforge_core::validation::validate_event(event)?;
        let (date_kind, date_val, date_val2) = decompose_date(&event.date);
        self.conn
            .execute(
                "INSERT INTO events (id, person_id, event_type, date_kind, date_value, date_value2, place_id, notes, partner_id, additional_parent_id, description, custom_type)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
                params![
                    event.id.as_str(),
                    event.person_id.as_str(),
                    event.event_type.to_string(),
                    date_kind,
                    date_val,
                    date_val2,
                    event.place_id.as_ref().map(|p| p.as_str()),
                    event.notes,
                    event.partner_id.as_ref().map(|p| p.as_str()),
                    event.additional_parent_id.as_ref().map(|p| p.as_str()),
                    event.description,
                    matches!(event.event_type, EventType::Other(_)),
                ],
            )
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;
        Ok(())
    }

    pub fn update_event(&self, event: &Event) -> KinforgeResult<()> {
        kinforge_core::validation::validate_event(event)?;
        let original = self.get_event(&event.id)?;
        if original.person_id != event.person_id
            || original.partner_id != event.partner_id
            || original.additional_parent_id != event.additional_parent_id
        {
            return Err(kinforge_core::KinforgeError::Validation("Event participants cannot be changed by an ordinary edit; use reviewed person reassignment".into()));
        }
        let (date_kind, date_val, date_val2) = decompose_date(&event.date);
        let affected = self
            .conn
            .execute(
                "UPDATE events SET event_type = ?2, date_kind = ?3, date_value = ?4,
                 date_value2 = ?5, place_id = ?6, notes = ?7, description = ?10, custom_type = ?12 WHERE id = ?1
                 AND person_id = ?11 AND partner_id IS ?8 AND additional_parent_id IS ?9",
                params![
                    event.id.as_str(),
                    event.event_type.to_string(),
                    date_kind,
                    date_val,
                    date_val2,
                    event.place_id.as_ref().map(|p| p.as_str()),
                    event.notes,
                    event.partner_id.as_ref().map(|p| p.as_str()),
                    event.additional_parent_id.as_ref().map(|p| p.as_str()),
                    event.description,
                    event.person_id.as_str(),
                    matches!(event.event_type, EventType::Other(_)),
                ],
            )
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;
        if affected == 0 {
            return Err(KinforgeError::NotFound {
                entity_type: "Event".to_string(),
                id: event.id.as_str(),
            });
        }
        Ok(())
    }

    pub fn get_event(&self, id: &EventId) -> KinforgeResult<Event> {
        self.conn
            .query_row(
                "SELECT id, person_id, event_type, date_kind, date_value, date_value2, place_id, notes, partner_id, additional_parent_id, description, custom_type
                 FROM events WHERE id = ?1",
                params![id.as_str()],
                row_to_event,
            )
            .map_err(|e| match e {
                rusqlite::Error::QueryReturnedNoRows => KinforgeError::NotFound {
                    entity_type: "Event".to_string(),
                    id: id.as_str(),
                },
                other => KinforgeError::Storage(other.to_string()),
            })
            .and_then(assemble_event)
    }

    pub fn list_events_for_person(&self, person_id: &PersonId) -> KinforgeResult<Vec<Event>> {
        fetch_event_rows(
            &self.conn,
            "SELECT id, person_id, event_type, date_kind, date_value, date_value2, place_id, notes, partner_id, additional_parent_id, description, custom_type
             FROM events WHERE person_id = ?1 OR partner_id = ?1 OR additional_parent_id = ?1 ORDER BY rowid",
            Some(&person_id.as_str()),
        )
        .map_err(|e| KinforgeError::Storage(e.to_string()))?
        .into_iter()
        .map(assemble_event)
        .collect()
    }

    /// Exact recorded locality only, never events inferred from a parent place.
    pub fn list_events_for_place(&self, place_id: &PlaceId) -> KinforgeResult<Vec<Event>> {
        fetch_event_rows(
            &self.conn,
            "SELECT id, person_id, event_type, date_kind, date_value, date_value2, place_id, notes, partner_id, additional_parent_id, description, custom_type
             FROM events WHERE place_id = ?1 ORDER BY rowid",
            Some(&place_id.as_str()),
        )
        .map_err(|e| KinforgeError::Storage(e.to_string()))?
        .into_iter()
        .map(assemble_event)
        .collect()
    }

    pub fn list_all_events(&self) -> KinforgeResult<Vec<Event>> {
        fetch_event_rows(
            &self.conn,
            "SELECT id, person_id, event_type, date_kind, date_value, date_value2, place_id, notes, partner_id, additional_parent_id, description, custom_type
             FROM events ORDER BY rowid",
            None,
        )
        .map_err(|e| KinforgeError::Storage(e.to_string()))?
        .into_iter()
        .map(assemble_event)
        .collect()
    }

    pub fn delete_event(&self, id: &EventId) -> KinforgeResult<()> {
        self.atomic(|| {
            self.conn
                .execute(
                    "DELETE FROM media_links WHERE entity_type='Event' AND entity_id=?1",
                    params![id.as_str()],
                )
                .map_err(|e| KinforgeError::Storage(e.to_string()))?;
            let affected = self
                .conn
                .execute("DELETE FROM events WHERE id = ?1", params![id.as_str()])
                .map_err(|e| KinforgeError::Storage(e.to_string()))?;
            if affected == 0 {
                return Err(KinforgeError::NotFound {
                    entity_type: "Event".to_string(),
                    id: id.as_str(),
                });
            }
            Ok(())
        })
    }

    // ── Places ───────────────────────────────────────────────────────────────

    pub fn insert_place(&self, place: &Place) -> KinforgeResult<()> {
        kinforge_core::validation::validate_place(place)?;
        self.conn
            .execute(
                "INSERT INTO places (id, name, latitude, longitude, parent_id) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![
                    place.id.as_str(),
                    place.name,
                    place.latitude,
                    place.longitude,
                    place.parent_id.as_ref().map(|p| p.as_str()),
                ],
            )
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;
        Ok(())
    }

    pub fn update_place(&self, place: &Place) -> KinforgeResult<()> {
        kinforge_core::validation::validate_place(place)?;
        let affected = self.conn
            .execute(
                "UPDATE places SET name = ?2, latitude = ?3, longitude = ?4, parent_id = ?5 WHERE id = ?1",
                params![
                    place.id.as_str(),
                    place.name,
                    place.latitude,
                    place.longitude,
                    place.parent_id.as_ref().map(|p| p.as_str()),
                ],
            )
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;
        if affected == 0 {
            return Err(KinforgeError::NotFound {
                entity_type: "Place".to_string(),
                id: place.id.as_str(),
            });
        }
        Ok(())
    }

    pub fn get_place(&self, id: &PlaceId) -> KinforgeResult<Place> {
        self.conn
            .query_row(
                "SELECT id, name, latitude, longitude, parent_id FROM places WHERE id = ?1",
                params![id.as_str()],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, Option<f64>>(2)?,
                        row.get::<_, Option<f64>>(3)?,
                        row.get::<_, Option<String>>(4)?,
                    ))
                },
            )
            .map_err(|e| match e {
                rusqlite::Error::QueryReturnedNoRows => KinforgeError::NotFound {
                    entity_type: "Place".to_string(),
                    id: id.as_str(),
                },
                other => KinforgeError::Storage(other.to_string()),
            })
            .and_then(|(id_str, name, lat, lon, parent_str)| {
                let pid = PlaceId::from_str(&id_str)
                    .map_err(|e| KinforgeError::Storage(e.to_string()))?;
                let parent_id = parent_str
                    .as_deref()
                    .map(PlaceId::from_str)
                    .transpose()
                    .map_err(|e| KinforgeError::Storage(e.to_string()))?;
                Ok(Place {
                    id: pid,
                    name,
                    latitude: lat,
                    longitude: lon,
                    parent_id,
                })
            })
    }

    pub fn list_places(&self) -> KinforgeResult<Vec<Place>> {
        self.query_places(
            "SELECT id,name,latitude,longitude,parent_id FROM places ORDER BY name,id",
            [],
        )
    }

    pub fn list_child_places(&self, id: &PlaceId) -> KinforgeResult<Vec<Place>> {
        self.query_places("SELECT id,name,latitude,longitude,parent_id FROM places WHERE parent_id=?1 ORDER BY name,id", params![id.as_str()])
    }

    /// Exact stored name, not case-folded or inferred geographic identity.
    pub fn list_places_with_exact_name(&self, name: &str) -> KinforgeResult<Vec<Place>> {
        self.query_places(
            "SELECT id,name,latitude,longitude,parent_id FROM places WHERE name=?1 ORDER BY id",
            params![name],
        )
    }

    fn query_places(
        &self,
        sql: &str,
        parameters: impl rusqlite::Params,
    ) -> KinforgeResult<Vec<Place>> {
        let mut stmt = self
            .conn
            .prepare(sql)
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;
        let rows = stmt
            .query_map(parameters, |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<f64>>(2)?,
                    r.get::<_, Option<f64>>(3)?,
                    r.get::<_, Option<String>>(4)?,
                ))
            })
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;
        rows.map(|row| {
            let (id, name, latitude, longitude, parent) =
                row.map_err(|e| KinforgeError::Storage(e.to_string()))?;
            Ok(Place {
                id: PlaceId::from_str(&id).map_err(|e| KinforgeError::Storage(e.to_string()))?,
                name,
                latitude,
                longitude,
                parent_id: parent
                    .as_deref()
                    .map(PlaceId::from_str)
                    .transpose()
                    .map_err(|e| KinforgeError::Storage(e.to_string()))?,
            })
        })
        .collect()
    }

    /// Only identical recorded locality metadata can be consolidated without loss.
    /// Similar names, alternate spellings, conflicting coordinates and different
    /// parent localities are not proof of identity.
    pub fn review_place_merge(
        &self,
        source: &PlaceId,
        target: &PlaceId,
    ) -> KinforgeResult<PlaceMergeReview> {
        self.atomic(|| {
            if source == target {
                return Err(KinforgeError::Validation("Select two distinct locality records".into()));
            }
            let source = self.get_place(source)?;
            let target = self.get_place(target)?;
            if source.name != target.name || source.latitude != target.latitude
                || source.longitude != target.longitude || source.parent_id != target.parent_id {
                return Err(KinforgeError::Validation("Locality metadata differs; resolve the evidence explicitly before consolidation".into()));
            }
            let mut seen = std::collections::HashSet::new();
            let mut next = target.parent_id.clone();
            while let Some(id) = next {
                if id == source.id || id == target.id || !seen.insert(id.clone()) {
                    return Err(KinforgeError::Validation("Cannot consolidate a cyclic locality hierarchy".into()));
                }
                next = self.get_place(&id)?.parent_id;
            }
            let mut children = self.list_child_places(&source.id)?;
            children.sort_by_key(|p| p.id.as_str());
            let mut events = self.list_events_for_place(&source.id)?;
            events.sort_by_key(|e| e.id.as_str());
            let jurisdictions = self.list_jurisdictions_for_place(&source.id)?;
            let locality_assertions = self.list_locality_assertions_for_place(&source.id)?;
            let target_locality_assertions = self.list_locality_assertions_for_place(&target.id)?;
            Ok(PlaceMergeReview { source, target, events, children, jurisdictions, locality_assertions, target_locality_assertions })
        })
    }

    /// Reconcile all known place references atomically; retain every event and
    /// jurisdiction identity and preserve their recorded evidence verbatim.
    /// Application callers must establish a recovery point before this mutation.
    pub fn merge_place_checked(&self, review: &PlaceMergeReview) -> KinforgeResult<Place> {
        self.atomic(|| {
            if self.review_place_merge(&review.source.id, &review.target.id)? != *review {
                return Err(KinforgeError::Validation("Locality records or dependencies changed; review again".into()));
            }
            let source = review.source.id.as_str();
            let target = review.target.id.as_str();
            for (sql, expected) in [
                ("UPDATE events SET place_id=?2 WHERE place_id=?1", review.events.len()),
                ("UPDATE places SET parent_id=?2 WHERE parent_id=?1", review.children.len()),
            ] {
                let changed = self.conn.execute(sql, params![source, target]).map_err(|e| KinforgeError::Storage(e.to_string()))?;
                if changed != expected {
                    return Err(KinforgeError::Validation("Locality dependency count changed".into()));
                }
            }
            for record in &review.jurisdictions {
                let mut updated = record.clone();
                updated.place_id = review.target.id.clone();
                updated.validate()?;
                let payload = serde_json::to_string(&updated).map_err(|e| KinforgeError::Storage(e.to_string()))?;
                let changed = self.conn.execute("UPDATE jurisdictions SET place_id=?2,payload=?3 WHERE id=?1 AND place_id=?4", params![updated.id.as_str(),target,payload,source]).map_err(|e| KinforgeError::Storage(e.to_string()))?;
                if changed != 1 {
                    return Err(KinforgeError::Validation("Jurisdiction changed during locality consolidation".into()));
                }
            }
            for record in &review.locality_assertions {
                let mut updated = record.clone();
                updated.place_id = review.target.id.clone();
                updated.validate()?;
                let payload = serde_json::to_string(&updated).map_err(|e| KinforgeError::Storage(e.to_string()))?;
                let changed = self.conn.execute("UPDATE locality_assertions SET place_id=?2,payload=?3 WHERE id=?1 AND place_id=?4", params![updated.id.as_str(),target,payload,source]).map_err(|e| KinforgeError::Storage(e.to_string()))?;
                if changed != 1 {
                    return Err(KinforgeError::Validation("Locality assertion changed during consolidation".into()));
                }
            }
            self.delete_place(&review.source.id)?;
            Ok(review.target.clone())
        })
    }

    pub fn delete_place(&self, id: &PlaceId) -> KinforgeResult<()> {
        let affected = self
            .conn
            .execute("DELETE FROM places WHERE id = ?1", params![id.as_str()])
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;
        if affected == 0 {
            return Err(KinforgeError::NotFound {
                entity_type: "Place".to_string(),
                id: id.as_str(),
            });
        }
        Ok(())
    }

    // ── Relationships ─────────────────────────────────────────────────────────

    pub fn insert_relationship(&self, rel: &Relationship) -> KinforgeResult<()> {
        kinforge_core::validation::validate_relationship(rel)?;
        self.conn
            .execute(
                "INSERT INTO relationships (id, rel_type, person1_id, person2_id, notes) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![
                    rel.id.as_str(),
                    rel.rel_type.to_string(),
                    rel.person1_id.as_str(),
                    rel.person2_id.as_str(),
                    rel.notes,
                ],
            )
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;
        Ok(())
    }

    pub fn update_relationship(&self, rel: &Relationship) -> KinforgeResult<()> {
        kinforge_core::validation::validate_relationship(rel)?;
        let affected = self.conn
            .execute(
                "UPDATE relationships SET rel_type = ?2, person1_id = ?3, person2_id = ?4, notes = ?5 WHERE id = ?1",
                params![
                    rel.id.as_str(),
                    rel.rel_type.to_string(),
                    rel.person1_id.as_str(),
                    rel.person2_id.as_str(),
                    rel.notes,
                ],
            )
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;
        if affected == 0 {
            return Err(KinforgeError::NotFound {
                entity_type: "Relationship".to_string(),
                id: rel.id.as_str(),
            });
        }
        Ok(())
    }

    pub fn get_relationship(&self, id: &RelationshipId) -> KinforgeResult<Relationship> {
        self.conn
            .query_row(
                "SELECT id, rel_type, person1_id, person2_id, notes FROM relationships WHERE id = ?1",
                params![id.as_str()],
                |row| Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, Option<String>>(4)?,
                )),
            )
            .map_err(|e| match e {
                rusqlite::Error::QueryReturnedNoRows => KinforgeError::NotFound {
                    entity_type: "Relationship".to_string(),
                    id: id.as_str(),
                },
                other => KinforgeError::Storage(other.to_string()),
            })
            .and_then(|(id_str, rt_str, p1_str, p2_str, notes)| {
                let rid = RelationshipId::from_str(&id_str)
                    .map_err(|e| KinforgeError::Storage(e.to_string()))?;
                let p1 = PersonId::from_str(&p1_str)
                    .map_err(|e| KinforgeError::Storage(e.to_string()))?;
                let p2 = PersonId::from_str(&p2_str)
                    .map_err(|e| KinforgeError::Storage(e.to_string()))?;
                let rel_type: RelationshipType = rt_str.parse()
                    .map_err(|e: KinforgeError| KinforgeError::Storage(e.to_string()))?;
                Ok(Relationship { id: rid, rel_type, person1_id: p1, person2_id: p2, notes })
            })
    }

    pub fn list_relationships_for_person(
        &self,
        person_id: &PersonId,
    ) -> KinforgeResult<Vec<Relationship>> {
        fetch_rel_rows(
            &self.conn,
            "SELECT id, rel_type, person1_id, person2_id, notes
             FROM relationships WHERE person1_id = ?1 OR person2_id = ?1 ORDER BY rowid",
            Some(&person_id.as_str()),
        )
        .map_err(|e| KinforgeError::Storage(e.to_string()))?
        .into_iter()
        .map(assemble_relationship)
        .collect()
    }

    pub fn list_all_relationships(&self) -> KinforgeResult<Vec<Relationship>> {
        fetch_rel_rows(
            &self.conn,
            "SELECT id, rel_type, person1_id, person2_id, notes FROM relationships ORDER BY rowid",
            None,
        )
        .map_err(|e| KinforgeError::Storage(e.to_string()))?
        .into_iter()
        .map(assemble_relationship)
        .collect()
    }

    pub fn delete_relationship(&self, id: &RelationshipId) -> KinforgeResult<()> {
        let affected = self
            .conn
            .execute(
                "DELETE FROM relationships WHERE id = ?1",
                params![id.as_str()],
            )
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;
        if affected == 0 {
            return Err(KinforgeError::NotFound {
                entity_type: "Relationship".to_string(),
                id: id.as_str(),
            });
        }
        Ok(())
    }

    // ── Independent evidence claims ──────────────────────────────────────────
    fn case_payload(case: &ResearchCase) -> KinforgeResult<String> {
        case.validate()?;
        let payload =
            serde_json::to_string(case).map_err(|e| KinforgeError::Storage(e.to_string()))?;
        if payload.len() > 16 * 1024 * 1024 {
            return Err(KinforgeError::Validation(
                "Research case exceeds 16 MiB".into(),
            ));
        }
        Ok(payload)
    }
    pub fn insert_jurisdiction(&self, record: &JurisdictionRecord) -> KinforgeResult<()> {
        record.validate()?;
        let payload =
            serde_json::to_string(record).map_err(|e| KinforgeError::Storage(e.to_string()))?;
        self.conn
            .execute(
                "INSERT INTO jurisdictions(id,place_id,payload) VALUES(?1,?2,?3)",
                params![record.id.as_str(), record.place_id.as_str(), payload],
            )
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;
        Ok(())
    }
    pub fn list_jurisdictions(&self) -> KinforgeResult<Vec<JurisdictionRecord>> {
        self.query_jurisdictions(
            "SELECT id,place_id,payload FROM jurisdictions ORDER BY id",
            [],
        )
    }

    pub fn list_jurisdictions_for_place(
        &self,
        id: &PlaceId,
    ) -> KinforgeResult<Vec<JurisdictionRecord>> {
        self.query_jurisdictions(
            "SELECT id,place_id,payload FROM jurisdictions WHERE place_id=?1 ORDER BY id",
            params![id.as_str()],
        )
    }

    fn query_jurisdictions(
        &self,
        sql: &str,
        parameters: impl rusqlite::Params,
    ) -> KinforgeResult<Vec<JurisdictionRecord>> {
        let mut stmt = self
            .conn
            .prepare(sql)
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;
        let rows = stmt
            .query_map(parameters, |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;
        let mut out = Vec::new();
        for row in rows {
            let (id, place, payload) = row.map_err(|e| KinforgeError::Storage(e.to_string()))?;
            if payload.len() > 131072 {
                return Err(KinforgeError::Storage(
                    "Oversized jurisdiction record".into(),
                ));
            }
            let r: JurisdictionRecord = serde_json::from_str(&payload)
                .map_err(|e| KinforgeError::Storage(e.to_string()))?;
            if r.id.as_str() != id || r.place_id.as_str() != place {
                return Err(KinforgeError::Storage(
                    "Jurisdiction identity mismatch".into(),
                ));
            }
            r.validate()?;
            out.push(r);
        }
        Ok(out)
    }
    pub fn insert_locality_assertion(&self, record: &LocalityAssertion) -> KinforgeResult<()> {
        record.validate()?;
        let payload =
            serde_json::to_string(record).map_err(|e| KinforgeError::Storage(e.to_string()))?;
        if payload.len() > 524288 {
            return Err(KinforgeError::Validation(
                "Oversized locality assertion".into(),
            ));
        }
        self.conn
            .execute(
                "INSERT INTO locality_assertions(id,place_id,payload) VALUES(?1,?2,?3)",
                params![record.id.as_str(), record.place_id.as_str(), payload],
            )
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;
        Ok(())
    }
    pub fn list_locality_assertions(&self) -> KinforgeResult<Vec<LocalityAssertion>> {
        self.query_locality_assertions(
            "SELECT id,place_id,payload FROM locality_assertions ORDER BY id",
            [],
        )
    }

    pub fn list_locality_assertions_for_place(
        &self,
        id: &PlaceId,
    ) -> KinforgeResult<Vec<LocalityAssertion>> {
        self.query_locality_assertions(
            "SELECT id,place_id,payload FROM locality_assertions WHERE place_id=?1 ORDER BY id",
            params![id.as_str()],
        )
    }

    fn query_locality_assertions(
        &self,
        sql: &str,
        parameters: impl rusqlite::Params,
    ) -> KinforgeResult<Vec<LocalityAssertion>> {
        let mut stmt = self
            .conn
            .prepare(sql)
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;
        let rows = stmt
            .query_map(parameters, |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;
        let mut out = Vec::new();
        for row in rows {
            let (id, place, payload) = row.map_err(|e| KinforgeError::Storage(e.to_string()))?;
            if payload.len() > 524288 {
                return Err(KinforgeError::Storage(
                    "Oversized locality_assertion record".into(),
                ));
            }
            let r: LocalityAssertion = serde_json::from_str(&payload)
                .map_err(|e| KinforgeError::Storage(e.to_string()))?;
            if r.id.as_str() != id || r.place_id.as_str() != place {
                return Err(KinforgeError::Storage(
                    "Locality assertion identity mismatch".into(),
                ));
            }
            r.validate()?;
            out.push(r);
        }
        Ok(out)
    }
    pub fn insert_research_case(&self, case: &ResearchCase) -> KinforgeResult<()> {
        let payload = Self::case_payload(case)?;
        self.conn
            .execute(
                "INSERT INTO research_cases(id,person_id,payload) VALUES(?1,?2,?3)",
                params![case.id.as_str(), case.person_id.as_str(), payload],
            )
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;
        Ok(())
    }
    pub fn list_research_cases(&self) -> KinforgeResult<Vec<ResearchCase>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id,person_id,payload FROM research_cases ORDER BY id")
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;
        let mut result = Vec::new();
        for row in rows {
            let (id, person, payload) = row.map_err(|e| KinforgeError::Storage(e.to_string()))?;
            if payload.len() > 16 * 1024 * 1024 {
                return Err(KinforgeError::Storage("Oversized research case".into()));
            }
            let c: ResearchCase = serde_json::from_str(&payload)
                .map_err(|e| KinforgeError::Storage(e.to_string()))?;
            if c.id.as_str() != id || c.person_id.as_str() != person {
                return Err(KinforgeError::Storage(
                    "Research case identity mismatch".into(),
                ));
            }
            c.validate()?;
            result.push(c);
        }
        Ok(result)
    }
    /// Only append a revision, comparing the entire original inside a reserved write.
    pub fn append_research_revision(
        &self,
        original: &ResearchCase,
        revision: ProofRevision,
    ) -> KinforgeResult<ResearchCase> {
        self.write_reserved(|| {
            let actual = self
                .list_research_cases()?
                .into_iter()
                .find(|c| c.id == original.id);
            if actual.as_ref() != Some(original) {
                return Err(KinforgeError::Validation(
                    "Research case changed; reopen before saving".into(),
                ));
            }
            let mut next = original.clone();
            next.revisions.push(revision);
            let payload = Self::case_payload(&next)?;
            self.conn
                .execute(
                    "UPDATE research_cases SET payload=?2 WHERE id=?1",
                    params![next.id.as_str(), payload],
                )
                .map_err(|e| KinforgeError::Storage(e.to_string()))?;
            Ok(next)
        })
    }

    pub fn insert_claim(&self, claim: &EvidenceClaim) -> KinforgeResult<()> {
        claim.validate()?;
        let payload =
            serde_json::to_string(claim).map_err(|e| KinforgeError::Storage(e.to_string()))?;
        self.conn
            .execute(
                "INSERT INTO evidence_claims(id,person_id,source_id,payload) VALUES(?1,?2,?3,?4)",
                params![
                    claim.id.as_str(),
                    claim.person_id.as_str(),
                    claim.source_id.as_str(),
                    payload
                ],
            )
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;
        Ok(())
    }

    pub fn update_claim(&self, claim: &EvidenceClaim) -> KinforgeResult<()> {
        claim.validate()?;
        let payload =
            serde_json::to_string(claim).map_err(|e| KinforgeError::Storage(e.to_string()))?;
        let n = self
            .conn
            .execute(
                "UPDATE evidence_claims SET person_id=?2,source_id=?3,payload=?4 WHERE id=?1",
                params![
                    claim.id.as_str(),
                    claim.person_id.as_str(),
                    claim.source_id.as_str(),
                    payload
                ],
            )
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;
        if n == 0 {
            return Err(KinforgeError::NotFound {
                entity_type: "Claim".into(),
                id: claim.id.as_str(),
            });
        }
        Ok(())
    }

    fn read_claim(row: &rusqlite::Row<'_>) -> rusqlite::Result<EvidenceClaim> {
        let id: String = row.get(0)?;
        let person: String = row.get(1)?;
        let source: String = row.get(2)?;
        let payload: String = row.get(3)?;
        let claim: EvidenceClaim =
            serde_json::from_str(&payload).map_err(|e| invalid_column(3, e))?;
        if claim.id.as_str() != id
            || claim.person_id.as_str() != person
            || claim.source_id.as_str() != source
        {
            return Err(invalid_column(
                3,
                "Claim identifiers disagree with stored references",
            ));
        }
        claim.validate().map_err(|e| invalid_column(3, e))?;
        Ok(claim)
    }

    pub fn get_claim(&self, id: &ClaimId) -> KinforgeResult<EvidenceClaim> {
        self.conn
            .query_row(
                "SELECT id,person_id,source_id,payload FROM evidence_claims WHERE id=?1",
                params![id.as_str()],
                Self::read_claim,
            )
            .map_err(|e| KinforgeError::Storage(e.to_string()))
    }

    pub fn list_claims(&self) -> KinforgeResult<Vec<EvidenceClaim>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id,person_id,source_id,payload FROM evidence_claims ORDER BY rowid")
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;
        let claims = stmt
            .query_map([], Self::read_claim)
            .map_err(|e| KinforgeError::Storage(e.to_string()))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;
        Ok(claims)
    }

    pub fn reassign_claims(&self, from: &PersonId, to: &PersonId) -> KinforgeResult<()> {
        self.atomic(|| {
            for mut claim in self
                .list_claims()?
                .into_iter()
                .filter(|c| c.person_id == *from)
            {
                claim.person_id = to.clone();
                self.update_claim(&claim)?;
            }
            Ok(())
        })
    }

    // ── Sources ───────────────────────────────────────────────────────────────

    pub fn insert_archival_repository(&self, record: &RepositoryRecord) -> KinforgeResult<()> {
        record.validate()?;
        let payload =
            serde_json::to_string(record).map_err(|e| KinforgeError::Storage(e.to_string()))?;
        self.conn
            .execute(
                "INSERT INTO archival_repositories(id,payload) VALUES (?1,?2)",
                params![record.id.as_str(), payload],
            )
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;
        Ok(())
    }

    pub fn get_archival_repository(&self, id: &RepositoryId) -> KinforgeResult<RepositoryRecord> {
        let payload: String = self
            .conn
            .query_row(
                "SELECT payload FROM archival_repositories WHERE id=?1",
                params![id.as_str()],
                |row| row.get(0),
            )
            .map_err(|e| match e {
                rusqlite::Error::QueryReturnedNoRows => KinforgeError::NotFound {
                    entity_type: "Archival repository".into(),
                    id: id.as_str(),
                },
                _ => KinforgeError::Storage(e.to_string()),
            })?;
        Self::decode_archival_repository(&id.as_str(), &payload)
    }

    fn decode_archival_repository(id: &str, payload: &str) -> KinforgeResult<RepositoryRecord> {
        let record: RepositoryRecord =
            serde_json::from_str(payload).map_err(|e| KinforgeError::Storage(e.to_string()))?;
        record.validate()?;
        if record.id.as_str() != id {
            return Err(KinforgeError::Storage(
                "Archival repository identity mismatch".into(),
            ));
        }
        Ok(record)
    }

    pub fn list_archival_repositories(&self) -> KinforgeResult<Vec<RepositoryRecord>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id,payload FROM archival_repositories ORDER BY id")
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;
        let rows = stmt
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;
        rows.map(|row| {
            let (id, payload) = row.map_err(|e| KinforgeError::Storage(e.to_string()))?;
            Self::decode_archival_repository(&id, &payload)
        })
        .collect()
    }

    pub fn update_archival_repository(&self, record: &RepositoryRecord) -> KinforgeResult<()> {
        record.validate()?;
        let payload =
            serde_json::to_string(record).map_err(|e| KinforgeError::Storage(e.to_string()))?;
        let count = self
            .conn
            .execute(
                "UPDATE archival_repositories SET payload=?2 WHERE id=?1",
                params![record.id.as_str(), payload],
            )
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;
        if count != 1 {
            return Err(KinforgeError::NotFound {
                entity_type: "Archival repository".into(),
                id: record.id.as_str(),
            });
        }
        Ok(())
    }

    pub fn delete_archival_repository(&self, id: &RepositoryId) -> KinforgeResult<()> {
        let count = self
            .conn
            .execute(
                "DELETE FROM archival_repositories WHERE id=?1",
                params![id.as_str()],
            )
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;
        if count != 1 {
            return Err(KinforgeError::NotFound {
                entity_type: "Archival repository".into(),
                id: id.as_str(),
            });
        }
        Ok(())
    }

    pub fn insert_source(&self, source: &Source) -> KinforgeResult<()> {
        kinforge_core::validation::validate_source(source)?;
        self.atomic(|| {
        self.conn
            .execute(
                "INSERT INTO sources (id, title, author, publication, year, repository, notes, repository_id)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    source.id.as_str(),
                    source.title,
                    source.author,
                    source.publication,
                    source.year,
                    source.repository,
                    source.notes,
                    source.repository_id.as_ref().map(RepositoryId::as_str),
                ],
            )
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;
        self.replace_repository_holdings(source)?;
        Ok(())
        })
    }

    pub fn update_source(&self, source: &Source) -> KinforgeResult<()> {
        kinforge_core::validation::validate_source(source)?;
        self.atomic(|| {
            let affected = self
                .conn
                .execute(
                    "UPDATE sources SET title = ?2, author = ?3, publication = ?4, year = ?5,
                 repository = ?6, notes = ?7, repository_id = ?8 WHERE id = ?1",
                    params![
                        source.id.as_str(),
                        source.title,
                        source.author,
                        source.publication,
                        source.year,
                        source.repository,
                        source.notes,
                        source.repository_id.as_ref().map(RepositoryId::as_str),
                    ],
                )
                .map_err(|e| KinforgeError::Storage(e.to_string()))?;
            if affected == 0 {
                return Err(KinforgeError::NotFound {
                    entity_type: "Source".to_string(),
                    id: source.id.as_str(),
                });
            }
            self.replace_repository_holdings(source)?;
            Ok(())
        })
    }

    fn replace_repository_holdings(&self, source: &Source) -> KinforgeResult<()> {
        let storage = |e: rusqlite::Error| KinforgeError::Storage(e.to_string());
        self.conn
            .execute(
                "DELETE FROM repository_holdings WHERE source_id=?1",
                params![source.id.as_str()],
            )
            .map_err(storage)?;
        for (position, holding) in source.repository_holdings.iter().enumerate() {
            let payload = serde_json::to_string(holding)
                .map_err(|e| KinforgeError::Storage(e.to_string()))?;
            self.conn.execute("INSERT INTO repository_holdings(source_id,position,repository_id,payload) VALUES (?1,?2,?3,?4)",
                params![source.id.as_str(),i64::try_from(position).map_err(|e| KinforgeError::Storage(e.to_string()))?,holding.repository_id.as_str(),payload]).map_err(storage)?;
        }
        Ok(())
    }

    fn read_repository_holdings(&self, id: &SourceId) -> KinforgeResult<Vec<RepositoryHolding>> {
        let storage = |e: rusqlite::Error| KinforgeError::Storage(e.to_string());
        let mut stmt = self.conn.prepare("SELECT position,repository_id,payload FROM repository_holdings WHERE source_id=?1 ORDER BY position").map_err(storage)?;
        let rows = stmt
            .query_map(params![id.as_str()], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })
            .map_err(storage)?;
        let mut holdings = Vec::new();
        for row in rows {
            let (position, repository_id, payload) = row.map_err(storage)?;
            let holding: RepositoryHolding = serde_json::from_str(&payload)
                .map_err(|e| KinforgeError::Storage(e.to_string()))?;
            if usize::try_from(position).ok() != Some(holdings.len())
                || holding.repository_id.as_str() != repository_id
            {
                return Err(KinforgeError::Storage(
                    "Repository holding position or identity mismatch".into(),
                ));
            }
            holdings.push(holding);
        }
        Ok(holdings)
    }

    pub fn get_source(&self, id: &SourceId) -> KinforgeResult<Source> {
        self.atomic(|| self.conn
            .query_row(
                "SELECT id, title, author, publication, year, repository, notes, repository_id FROM sources WHERE id = ?1",
                params![id.as_str()],
                |row| Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, Option<String>>(3)?,
                    row.get::<_, Option<i32>>(4)?,
                    row.get::<_, Option<String>>(5)?,
                    row.get::<_, Option<String>>(6)?,
                    row.get::<_, Option<String>>(7)?,
                )),
            )
            .map_err(|e| match e {
                rusqlite::Error::QueryReturnedNoRows => KinforgeError::NotFound {
                    entity_type: "Source".to_string(),
                    id: id.as_str(),
                },
                other => KinforgeError::Storage(other.to_string()),
            })
            .and_then(|(id_str, title, author, publication, year, repository, notes, repository_id)| {
                let sid = SourceId::from_str(&id_str)
                    .map_err(|e| KinforgeError::Storage(e.to_string()))?;
                let repository_holdings = self.read_repository_holdings(&sid)?;
                let source = Source { id: sid, title, author, publication, year, repository, notes, repository_id: repository_id.as_deref().map(RepositoryId::from_str).transpose().map_err(|e| KinforgeError::Storage(e.to_string()))?, repository_holdings };
                kinforge_core::validation::validate_source(&source)?;
                Ok(source)
            }))
    }

    pub fn list_sources(&self) -> KinforgeResult<Vec<Source>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id FROM sources ORDER BY title")
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;

        let ids: Vec<String> = stmt
            .query_map([], |row| row.get(0))
            .map_err(|e| KinforgeError::Storage(e.to_string()))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;

        ids.iter()
            .map(|id| {
                let sid =
                    SourceId::from_str(id).map_err(|e| KinforgeError::Storage(e.to_string()))?;
                self.get_source(&sid)
            })
            .collect()
    }

    pub fn delete_source(&self, id: &SourceId) -> KinforgeResult<()> {
        self.atomic(|| {
            self.conn
                .execute(
                    "DELETE FROM media_links WHERE entity_type='Source' AND entity_id=?1",
                    params![id.as_str()],
                )
                .map_err(|e| KinforgeError::Storage(e.to_string()))?;
            let affected = self
                .conn
                .execute("DELETE FROM sources WHERE id = ?1", params![id.as_str()])
                .map_err(|e| KinforgeError::Storage(e.to_string()))?;
            if affected == 0 {
                return Err(KinforgeError::NotFound {
                    entity_type: "Source".to_string(),
                    id: id.as_str(),
                });
            }
            Ok(())
        })
    }

    // ── Citations ─────────────────────────────────────────────────────────────

    pub fn insert_citation(&self, citation: &Citation) -> KinforgeResult<()> {
        self.conn
            .execute(
                "INSERT INTO citations (id, source_id, event_id, page, confidence, notes)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    citation.id.as_str(),
                    citation.source_id.as_str(),
                    citation.event_id.as_str(),
                    citation.page,
                    citation.confidence.to_string(),
                    citation.notes,
                ],
            )
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;
        Ok(())
    }

    pub fn update_citation(&self, citation: &Citation) -> KinforgeResult<()> {
        let affected = self
            .conn
            .execute(
                "UPDATE citations SET page = ?2, confidence = ?3, notes = ?4 WHERE id = ?1",
                params![
                    citation.id.as_str(),
                    citation.page,
                    citation.confidence.to_string(),
                    citation.notes,
                ],
            )
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;
        if affected == 0 {
            return Err(KinforgeError::NotFound {
                entity_type: "Citation".to_string(),
                id: citation.id.as_str(),
            });
        }
        Ok(())
    }

    pub fn get_citation(&self, id: &CitationId) -> KinforgeResult<Citation> {
        self.conn
            .query_row(
                "SELECT id, source_id, event_id, page, confidence, notes FROM citations WHERE id = ?1",
                params![id.as_str()],
                |row| Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, Option<String>>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, Option<String>>(5)?,
                )),
            )
            .map_err(|e| match e {
                rusqlite::Error::QueryReturnedNoRows => KinforgeError::NotFound {
                    entity_type: "Citation".to_string(),
                    id: id.as_str(),
                },
                other => KinforgeError::Storage(other.to_string()),
            })
            .and_then(|(id_str, sid_str, eid_str, page, conf_str, notes)| {
                let cid = CitationId::from_str(&id_str)
                    .map_err(|e| KinforgeError::Storage(e.to_string()))?;
                let sid = SourceId::from_str(&sid_str)
                    .map_err(|e| KinforgeError::Storage(e.to_string()))?;
                let eid = EventId::from_str(&eid_str)
                    .map_err(|e| KinforgeError::Storage(e.to_string()))?;
                let confidence: ConfidenceLevel = conf_str.parse::<ConfidenceLevel>().map_err(|e| KinforgeError::Storage(e.to_string()))?;
                Ok(Citation { id: cid, source_id: sid, event_id: eid, page, confidence, notes })
            })
    }

    pub fn list_citations_for_event(&self, event_id: &EventId) -> KinforgeResult<Vec<Citation>> {
        fetch_citation_rows(
            &self.conn,
            "SELECT id, source_id, event_id, page, confidence, notes
             FROM citations WHERE event_id = ?1 ORDER BY rowid",
            Some(&event_id.as_str()),
        )
        .map_err(|e| KinforgeError::Storage(e.to_string()))?
        .into_iter()
        .map(assemble_citation)
        .collect()
    }

    pub fn list_all_citations(&self) -> KinforgeResult<Vec<Citation>> {
        fetch_citation_rows(
            &self.conn,
            "SELECT id, source_id, event_id, page, confidence, notes FROM citations ORDER BY rowid",
            None,
        )
        .map_err(|e| KinforgeError::Storage(e.to_string()))?
        .into_iter()
        .map(assemble_citation)
        .collect()
    }

    pub fn delete_citation(&self, id: &CitationId) -> KinforgeResult<()> {
        let affected = self
            .conn
            .execute("DELETE FROM citations WHERE id = ?1", params![id.as_str()])
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;
        if affected == 0 {
            return Err(KinforgeError::NotFound {
                entity_type: "Citation".to_string(),
                id: id.as_str(),
            });
        }
        Ok(())
    }

    /// List all citations that reference a given source.
    pub fn list_citations_for_source(&self, source_id: &SourceId) -> KinforgeResult<Vec<Citation>> {
        fetch_citation_rows(
            &self.conn,
            "SELECT id, source_id, event_id, page, confidence, notes
             FROM citations WHERE source_id = ?1 ORDER BY rowid",
            Some(&source_id.as_str()),
        )
        .map_err(|e| KinforgeError::Storage(e.to_string()))?
        .into_iter()
        .map(assemble_citation)
        .collect()
    }

    /// Keep task and media link identities during a transactional person merge.
    pub fn reassign_person_attachments(
        &self,
        from: &PersonId,
        to: &PersonId,
    ) -> KinforgeResult<()> {
        self.atomic(|| {
            self.conn.execute("UPDATE research_tasks SET person_id=?2 WHERE person_id=?1",
                params![from.as_str(), to.as_str()]).map_err(|e| KinforgeError::Storage(e.to_string()))?;
            self.conn.execute("UPDATE media_links SET entity_id=?2 WHERE entity_type='Person' AND entity_id=?1",
                params![from.as_str(), to.as_str()]).map_err(|e| KinforgeError::Storage(e.to_string()))?;
            Ok(())
        })
    }

    /// Reassign all events from `from` to `to` (for person merge).
    pub fn reassign_events_to_person(
        &self,
        from: &PersonId,
        to: &PersonId,
    ) -> KinforgeResult<usize> {
        self.conn
            .execute(
                "UPDATE events SET person_id = CASE WHEN person_id = ?1 THEN ?2 ELSE person_id END,
                 partner_id = CASE WHEN partner_id = ?1 THEN ?2 ELSE partner_id END,
                 additional_parent_id = CASE WHEN additional_parent_id = ?1 THEN ?2 ELSE additional_parent_id END
                 WHERE person_id = ?1 OR partner_id = ?1 OR additional_parent_id = ?1",
                params![from.as_str(), to.as_str()],
            )
            .map_err(|e| KinforgeError::Storage(e.to_string()))
    }

    /// Reassign all relationships involving `from` to use `to` instead.
    ///
    /// Reassigns both ends atomically. Conflicting links are rejected.
    pub fn reassign_relationships_to_person(
        &self,
        from: &PersonId,
        to: &PersonId,
    ) -> KinforgeResult<()> {
        // Never erase recorded links as a side effect of reassignment.
        self.atomic(|| {
            if from == to {
                return Err(KinforgeError::Validation(
                    "Cannot reassign relationships to the same person".into(),
                ));
            }
            self.get_person(to)?;
            for mut rel in self.list_relationships_for_person(from)? {
                if rel.person1_id == *from {
                    rel.person1_id = to.clone();
                }
                if rel.person2_id == *from {
                    rel.person2_id = to.clone();
                }
                self.update_relationship(&rel)?;
            }
            Ok(())
        })
    }

    // ── Statistics ────────────────────────────────────────────────────────────

    pub fn stats(&self) -> KinforgeResult<DatabaseStats> {
        let people = self
            .conn
            .query_row("SELECT COUNT(*) FROM people", [], |r| r.get::<_, i64>(0))
            .map_err(|e| KinforgeError::Storage(e.to_string()))? as u64;
        let events = self
            .conn
            .query_row("SELECT COUNT(*) FROM events", [], |r| r.get::<_, i64>(0))
            .map_err(|e| KinforgeError::Storage(e.to_string()))? as u64;
        let sources = self
            .conn
            .query_row("SELECT COUNT(*) FROM sources", [], |r| r.get::<_, i64>(0))
            .map_err(|e| KinforgeError::Storage(e.to_string()))? as u64;
        let citations = self
            .conn
            .query_row("SELECT COUNT(*) FROM citations", [], |r| r.get::<_, i64>(0))
            .map_err(|e| KinforgeError::Storage(e.to_string()))? as u64;
        let relationships = self
            .conn
            .query_row("SELECT COUNT(*) FROM relationships", [], |r| {
                r.get::<_, i64>(0)
            })
            .map_err(|e| KinforgeError::Storage(e.to_string()))? as u64;
        let places = self
            .conn
            .query_row("SELECT COUNT(*) FROM places", [], |r| r.get::<_, i64>(0))
            .map_err(|e| KinforgeError::Storage(e.to_string()))? as u64;

        Ok(DatabaseStats {
            people,
            events,
            sources,
            citations,
            relationships,
            places,
        })
    }

    // ── Full-text search (FTS5) ──────────────────────────────────────────────

    /// Rebuild the derived index atomically, including its clean marker.
    pub fn rebuild_fts_index(&self) -> KinforgeResult<()> {
        self.atomic(|| self.rebuild_fts_index_inner())
    }

    fn rebuild_fts_index_inner(&self) -> KinforgeResult<()> {
        self.conn
            .execute("DELETE FROM fts_index", [])
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;

        // Person names
        self.conn
            .execute_batch(
                "INSERT INTO fts_index(body, entity_type, entity_id)
                 SELECT TRIM(COALESCE(given,'') || ' ' || COALESCE(surname,'')),
                        'person', person_id
                 FROM person_names
                 WHERE given IS NOT NULL OR surname IS NOT NULL",
            )
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;

        // Person notes
        self.conn
            .execute_batch(
                "INSERT INTO fts_index(body, entity_type, entity_id)
                 SELECT notes, 'person', id FROM people WHERE notes IS NOT NULL",
            )
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;

        // Event notes
        self.conn
            .execute_batch(
                "INSERT INTO fts_index(body, entity_type, entity_id)
                 SELECT notes, 'event', id FROM events WHERE notes IS NOT NULL
                 UNION ALL SELECT description, 'event', id FROM events WHERE description IS NOT NULL",
            )
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;

        // Source titles + authors
        self.conn
            .execute_batch(
                "INSERT INTO fts_index(body, entity_type, entity_id)
                 SELECT TRIM(title || ' ' || COALESCE(author,'')), 'source', id FROM sources",
            )
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;

        // Source notes
        self.conn
            .execute_batch(
                "INSERT INTO fts_index(body, entity_type, entity_id)
                 SELECT notes, 'source', id FROM sources WHERE notes IS NOT NULL",
            )
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;

        // Place names
        self.conn
            .execute_batch(
                "INSERT INTO fts_index(body, entity_type, entity_id)
                 SELECT name, 'place', id FROM places",
            )
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;

        let updated = self
            .conn
            .execute("UPDATE fts_state SET dirty=0 WHERE id=1", [])
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;
        if updated != 1 {
            return Err(KinforgeError::Storage(
                "Missing full-text index state".into(),
            ));
        }
        Ok(())
    }

    /// Reuse a clean index. Rebuild only after authoritative indexed records
    /// change; invalidation, refresh and query share a transactional snapshot.
    /// Returns the first 100 relevance-ranked matching text fragments.
    pub fn search_fulltext(&self, query: &str) -> KinforgeResult<Vec<FtsResult>> {
        self.with_fresh_fts(|| self.query_fulltext(query, 100, 0))
    }

    /// Retrieve any page without a total-result cap. Page size bounds memory,
    /// not discovery. Separate requests may observe intervening edits.
    pub fn search_fulltext_page(
        &self,
        query: &str,
        limit: u32,
        offset: u64,
    ) -> KinforgeResult<FtsPage> {
        if !(1..=1000).contains(&limit) {
            return Err(KinforgeError::Validation(
                "Full-text page size must be 1 through 1000".into(),
            ));
        }
        let sql_offset = i64::try_from(offset).map_err(|_| {
            KinforgeError::Validation("Full-text offset exceeds SQLite range".into())
        })?;
        self.with_fresh_fts(|| {
            let total: i64 = self
                .conn
                .query_row(
                    "SELECT COUNT(*) FROM fts_index WHERE fts_index MATCH ?1",
                    params![query],
                    |r| r.get(0),
                )
                .map_err(|e| KinforgeError::Storage(e.to_string()))?;
            let total = u64::try_from(total)
                .map_err(|_| KinforgeError::Storage("Invalid negative full-text count".into()))?;
            let results = if offset >= total {
                Vec::new()
            } else {
                self.query_fulltext(query, limit, sql_offset)?
            };
            Ok(FtsPage {
                total,
                offset,
                results,
            })
        })
    }

    fn with_fresh_fts<T>(
        &self,
        operation: impl FnOnce() -> KinforgeResult<T>,
    ) -> KinforgeResult<T> {
        self.atomic(|| {
            let dirty: bool = self
                .conn
                .query_row("SELECT dirty FROM fts_state WHERE id=1", [], |r| r.get(0))
                .map_err(|e| KinforgeError::Storage(e.to_string()))?;
            if dirty {
                self.rebuild_fts_index_inner()?;
            }
            operation()
        })
    }

    fn query_fulltext(
        &self,
        query: &str,
        limit: u32,
        offset: i64,
    ) -> KinforgeResult<Vec<FtsResult>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT entity_type, entity_id, body
                 FROM fts_index
                 WHERE fts_index MATCH ?1
                 ORDER BY rank, rowid
                 LIMIT ?2 OFFSET ?3",
            )
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;

        let rows = stmt
            .query_map(params![query, limit, offset], |row| {
                Ok(FtsResult {
                    entity_type: row.get(0)?,
                    entity_id: row.get(1)?,
                    snippet: row.get(2)?,
                })
            })
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;

        rows.map(|r| r.map_err(|e| KinforgeError::Storage(e.to_string())))
            .collect()
    }

    // ── Media ────────────────────────────────────────────────────────────────

    pub fn insert_media(&self, media: &Media) -> KinforgeResult<()> {
        self.conn
            .execute(
                "INSERT INTO media (id, title, path, url, media_type, description, date)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    media.id.as_str(),
                    media.title,
                    media.path,
                    media.url,
                    media.media_type.to_string(),
                    media.description,
                    media.date,
                ],
            )
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;
        Ok(())
    }

    pub fn update_media(&self, media: &Media) -> KinforgeResult<()> {
        let affected = self
            .conn
            .execute(
                "UPDATE media SET title=?2, path=?3, url=?4, media_type=?5, description=?6, date=?7
                 WHERE id=?1",
                params![
                    media.id.as_str(),
                    media.title,
                    media.path,
                    media.url,
                    media.media_type.to_string(),
                    media.description,
                    media.date,
                ],
            )
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;
        if affected == 0 {
            return Err(KinforgeError::NotFound {
                entity_type: "Media".to_string(),
                id: media.id.as_str(),
            });
        }
        Ok(())
    }

    pub fn delete_media(&self, id: &MediaId) -> KinforgeResult<()> {
        self.conn
            .execute("DELETE FROM media WHERE id = ?1", params![id.as_str()])
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;
        Ok(())
    }

    pub fn get_media(&self, id: &MediaId) -> KinforgeResult<Media> {
        self.conn
            .query_row(
                "SELECT id, title, path, url, media_type, description, date FROM media WHERE id=?1",
                params![id.as_str()],
                Self::row_to_media,
            )
            .map_err(|e| match e {
                rusqlite::Error::QueryReturnedNoRows => KinforgeError::NotFound {
                    entity_type: "Media".to_string(),
                    id: id.as_str(),
                },
                other => KinforgeError::Storage(other.to_string()),
            })
    }

    pub fn list_media(&self) -> KinforgeResult<Vec<Media>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, title, path, url, media_type, description, date FROM media ORDER BY title",
            )
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;
        let rows = stmt
            .query_map([], Self::row_to_media)
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;
        rows.map(|r| r.map_err(|e| KinforgeError::Storage(e.to_string())))
            .collect()
    }

    fn row_to_media(row: &rusqlite::Row<'_>) -> rusqlite::Result<Media> {
        let media_type_str: String = row.get(4)?;
        let media_type = media_type_str
            .parse::<MediaType>()
            .map_err(|e| invalid_column(4, e))?;
        Ok(Media {
            id: MediaId::from_str(&row.get::<_, String>(0)?).map_err(|e| invalid_column(0, e))?,
            title: row.get(1)?,
            path: row.get(2)?,
            url: row.get(3)?,
            media_type,
            description: row.get(5)?,
            date: row.get(6)?,
        })
    }

    /// Store one immutable original per media record. No in-place replacement.
    pub fn insert_original(
        &self,
        original: &crate::originals::ManagedOriginal,
    ) -> KinforgeResult<()> {
        original.verify()?;
        self.conn.execute("INSERT INTO managed_originals(media_id, filename, sha256, data) VALUES(?1,?2,?3,?4)",
            params![original.media_id.as_str(), original.filename, original.sha256, original.bytes])
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;
        Ok(())
    }

    pub fn list_original_info(&self) -> KinforgeResult<Vec<crate::originals::OriginalInfo>> {
        let mut stmt = self.conn.prepare("SELECT media_id, filename, sha256, length(data) FROM managed_originals ORDER BY media_id")
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;
        let rows = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, i64>(3)?,
                ))
            })
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;
        rows.map(|row| {
            let (id, filename, sha256, size_bytes) =
                row.map_err(|e| KinforgeError::Storage(e.to_string()))?;
            let media_id =
                MediaId::from_str(&id).map_err(|e| KinforgeError::Storage(e.to_string()))?;
            Ok(crate::originals::OriginalInfo {
                media_id,
                filename,
                sha256,
                size_bytes: u64::try_from(size_bytes)
                    .map_err(|e| KinforgeError::Storage(e.to_string()))?,
            })
        })
        .collect()
    }

    pub fn get_original(&self, id: &MediaId) -> KinforgeResult<crate::originals::ManagedOriginal> {
        let original = self
            .conn
            .query_row(
                "SELECT filename, sha256, data FROM managed_originals WHERE media_id=?1",
                params![id.as_str()],
                |row| {
                    Ok(crate::originals::ManagedOriginal {
                        media_id: id.clone(),
                        filename: row.get(0)?,
                        sha256: row.get(1)?,
                        bytes: row.get(2)?,
                    })
                },
            )
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;
        original.verify()?;
        Ok(original)
    }

    pub fn list_portable_originals(
        &self,
    ) -> KinforgeResult<Vec<crate::originals::ManagedOriginal>> {
        let info = self.list_original_info()?;
        if info.iter().map(|i| i.size_bytes).sum::<u64>()
            > crate::originals::MAX_PORTABLE_ORIGINAL_BYTES
        {
            return Err(KinforgeError::ImportExport("Managed originals exceed 128 MiB portable archive limit; use a verified SQLite backup instead".into()));
        }
        info.iter()
            .map(|i| self.get_original(&i.media_id))
            .collect()
    }

    // ── Media Links ──────────────────────────────────────────────────────────

    pub fn insert_media_link(&self, link: &MediaLink) -> KinforgeResult<()> {
        self.atomic(|| {
            match link.entity_type {
                MediaEntityType::Person => {
                    self.get_person(&PersonId::from_str(&link.entity_id).map_err(|e| {
                        KinforgeError::Validation(format!("Invalid media entity ID: {e}"))
                    })?)?;
                }
                MediaEntityType::Event => {
                    self.get_event(&EventId::from_str(&link.entity_id).map_err(|e| {
                        KinforgeError::Validation(format!("Invalid media entity ID: {e}"))
                    })?)?;
                }
                MediaEntityType::Source => {
                    self.get_source(&SourceId::from_str(&link.entity_id).map_err(|e| {
                        KinforgeError::Validation(format!("Invalid media entity ID: {e}"))
                    })?)?;
                }
            }
            self.conn
                .execute(
                    "INSERT INTO media_links (id, media_id, entity_type, entity_id)
                 VALUES (?1, ?2, ?3, ?4)",
                    params![
                        link.id.as_str(),
                        link.media_id.as_str(),
                        link.entity_type.to_string(),
                        link.entity_id,
                    ],
                )
                .map_err(|e| KinforgeError::Storage(e.to_string()))?;
            Ok(())
        })
    }

    pub fn delete_media_link(&self, id: &MediaLinkId) -> KinforgeResult<()> {
        self.conn
            .execute("DELETE FROM media_links WHERE id=?1", params![id.as_str()])
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;
        Ok(())
    }

    pub fn list_media_links_for_media(&self, media_id: &MediaId) -> KinforgeResult<Vec<MediaLink>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, media_id, entity_type, entity_id
                 FROM media_links WHERE media_id=?1 ORDER BY id",
            )
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;
        let rows = stmt
            .query_map(params![media_id.as_str()], Self::row_to_media_link)
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;
        rows.map(|r| r.map_err(|e| KinforgeError::Storage(e.to_string())))
            .collect()
    }

    pub fn list_media_for_entity(
        &self,
        entity_type: &MediaEntityType,
        entity_id: &str,
    ) -> KinforgeResult<Vec<Media>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT DISTINCT m.id, m.title, m.path, m.url, m.media_type, m.description, m.date
                 FROM media m
                 JOIN media_links ml ON ml.media_id = m.id
                 WHERE ml.entity_type = ?1 AND ml.entity_id = ?2
                 ORDER BY m.title",
            )
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;
        let rows = stmt
            .query_map(
                params![entity_type.to_string(), entity_id],
                Self::row_to_media,
            )
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;
        rows.map(|r| r.map_err(|e| KinforgeError::Storage(e.to_string())))
            .collect()
    }

    fn row_to_media_link(row: &rusqlite::Row<'_>) -> rusqlite::Result<MediaLink> {
        let entity_type_str: String = row.get(2)?;
        let entity_type = entity_type_str
            .parse::<MediaEntityType>()
            .map_err(|e| invalid_column(2, e))?;
        Ok(MediaLink {
            id: MediaLinkId::from_str(&row.get::<_, String>(0)?)
                .map_err(|e| invalid_column(0, e))?,
            media_id: MediaId::from_str(&row.get::<_, String>(1)?)
                .map_err(|e| invalid_column(1, e))?,
            entity_type,
            entity_id: row.get(3)?,
        })
    }

    // ── Research Tasks ───────────────────────────────────────────────────────

    pub fn insert_task(&self, task: &Task) -> KinforgeResult<()> {
        self.conn
            .execute(
                "INSERT INTO research_tasks
                 (id, description, person_id, priority, status, notes, created, updated)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
                params![
                    task.id.as_str(),
                    task.description,
                    task.person_id.as_ref().map(|p| p.as_str()),
                    task.priority.to_string(),
                    task.status.to_string(),
                    task.notes,
                    task.created,
                    task.updated,
                ],
            )
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;
        Ok(())
    }

    pub fn update_task(&self, task: &Task) -> KinforgeResult<()> {
        let affected = self
            .conn
            .execute(
                "UPDATE research_tasks
                 SET description=?2, person_id=?3, priority=?4, status=?5,
                     notes=?6, updated=?7
                 WHERE id=?1",
                params![
                    task.id.as_str(),
                    task.description,
                    task.person_id.as_ref().map(|p| p.as_str()),
                    task.priority.to_string(),
                    task.status.to_string(),
                    task.notes,
                    task.updated,
                ],
            )
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;
        if affected == 0 {
            return Err(KinforgeError::NotFound {
                entity_type: "Task".to_string(),
                id: task.id.as_str(),
            });
        }
        Ok(())
    }

    pub fn delete_task(&self, id: &TaskId) -> KinforgeResult<()> {
        self.conn
            .execute(
                "DELETE FROM research_tasks WHERE id=?1",
                params![id.as_str()],
            )
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;
        Ok(())
    }

    pub fn get_task(&self, id: &TaskId) -> KinforgeResult<Task> {
        self.conn
            .query_row(
                "SELECT id,description,person_id,priority,status,notes,created,updated
                 FROM research_tasks WHERE id=?1",
                params![id.as_str()],
                Self::row_to_task,
            )
            .map_err(|e| match e {
                rusqlite::Error::QueryReturnedNoRows => KinforgeError::NotFound {
                    entity_type: "Task".to_string(),
                    id: id.as_str(),
                },
                other => KinforgeError::Storage(other.to_string()),
            })
    }

    pub fn list_tasks(&self) -> KinforgeResult<Vec<Task>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id,description,person_id,priority,status,notes,created,updated
                 FROM research_tasks
                 ORDER BY CASE status WHEN 'InProgress' THEN 0 WHEN 'Pending' THEN 1 ELSE 2 END,
                          CASE priority WHEN 'High' THEN 0 WHEN 'Medium' THEN 1 ELSE 2 END,
                          created",
            )
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;
        let rows = stmt
            .query_map([], Self::row_to_task)
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;
        rows.map(|r| r.map_err(|e| KinforgeError::Storage(e.to_string())))
            .collect()
    }

    pub fn list_tasks_for_person(&self, person_id: &PersonId) -> KinforgeResult<Vec<Task>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id,description,person_id,priority,status,notes,created,updated
                 FROM research_tasks WHERE person_id=?1
                 ORDER BY created",
            )
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;
        let rows = stmt
            .query_map(params![person_id.as_str()], Self::row_to_task)
            .map_err(|e| KinforgeError::Storage(e.to_string()))?;
        rows.map(|r| r.map_err(|e| KinforgeError::Storage(e.to_string())))
            .collect()
    }

    fn row_to_task(row: &rusqlite::Row<'_>) -> rusqlite::Result<Task> {
        let priority: TaskPriority = row
            .get::<_, String>(3)?
            .parse()
            .map_err(|e| invalid_column(3, e))?;
        let status: TaskStatus = row
            .get::<_, String>(4)?
            .parse()
            .map_err(|e| invalid_column(4, e))?;
        let person_id_str: Option<String> = row.get(2)?;
        let person_id = person_id_str
            .as_deref()
            .map(PersonId::from_str)
            .transpose()
            .map_err(|e| invalid_column(2, e))?;
        Ok(Task {
            id: TaskId::from_str(&row.get::<_, String>(0)?).map_err(|e| invalid_column(0, e))?,
            description: row.get(1)?,
            person_id,
            priority,
            status,
            notes: row.get(5)?,
            created: row.get(6)?,
            updated: row.get(7)?,
        })
    }
}

fn invalid_column(index: usize, error: impl std::fmt::Display) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(
        index,
        rusqlite::types::Type::Text,
        Box::new(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            error.to_string(),
        )),
    )
}

// ── Row helpers ───────────────────────────────────────────────────────────────

type EventRow = (
    String,
    String,
    String,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    bool,
);

// ── Standalone query helpers (stmt fully scoped inside each fn) ───────────────

fn fetch_event_rows(
    conn: &Connection,
    sql: &str,
    param: Option<&str>,
) -> rusqlite::Result<Vec<EventRow>> {
    let mut stmt = conn.prepare(sql)?;
    match param {
        Some(p) => stmt.query_map([p], row_to_event)?.collect(),
        None => stmt.query_map([], row_to_event)?.collect(),
    }
}

fn fetch_rel_rows(
    conn: &Connection,
    sql: &str,
    param: Option<&str>,
) -> rusqlite::Result<Vec<RelRow>> {
    let mut stmt = conn.prepare(sql)?;
    match param {
        Some(p) => stmt
            .query_map([p], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, Option<String>>(4)?,
                ))
            })?
            .collect(),
        None => stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, Option<String>>(4)?,
                ))
            })?
            .collect(),
    }
}

fn fetch_citation_rows(
    conn: &Connection,
    sql: &str,
    param: Option<&str>,
) -> rusqlite::Result<Vec<CitationRow>> {
    let mut stmt = conn.prepare(sql)?;
    match param {
        Some(p) => stmt
            .query_map([p], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, Option<String>>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, Option<String>>(5)?,
                ))
            })?
            .collect(),
        None => stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, Option<String>>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, Option<String>>(5)?,
                ))
            })?
            .collect(),
    }
}

fn row_to_event(row: &rusqlite::Row<'_>) -> rusqlite::Result<EventRow> {
    Ok((
        row.get(0)?,
        row.get(1)?,
        row.get(2)?,
        row.get(3)?,
        row.get(4)?,
        row.get(5)?,
        row.get(6)?,
        row.get(7)?,
        row.get(8)?,
        row.get(9)?,
        row.get(10)?,
        row.get(11)?,
    ))
}

fn assemble_event(
    (
        id_str,
        pid_str,
        et_str,
        dk,
        dv,
        dv2,
        place_str,
        notes,
        partner_str,
        additional_parent_str,
        description,
        custom_type,
    ): EventRow,
) -> KinforgeResult<Event> {
    let eid = EventId::from_str(&id_str).map_err(|e| KinforgeError::Storage(e.to_string()))?;
    let pid = PersonId::from_str(&pid_str).map_err(|e| KinforgeError::Storage(e.to_string()))?;
    let event_type: EventType = if custom_type {
        EventType::Other(et_str)
    } else {
        et_str.parse().unwrap_or(EventType::Other(et_str))
    };
    let date = match dk.as_deref() {
        Some(kind) => Some(
            EventDate::from_parts(kind, dv.as_deref(), dv2.as_deref()).ok_or_else(|| {
                KinforgeError::Storage(format!("Invalid stored date for event {eid}"))
            })?,
        ),
        None if dv.is_none() && dv2.is_none() => None,
        None => {
            return Err(KinforgeError::Storage(format!(
                "Missing date kind for event {eid}"
            )))
        }
    };
    let place_id = place_str
        .as_deref()
        .map(PlaceId::from_str)
        .transpose()
        .map_err(|e| KinforgeError::Storage(e.to_string()))?;
    Ok(Event {
        id: eid,
        person_id: pid,
        partner_id: partner_str
            .as_deref()
            .map(PersonId::from_str)
            .transpose()
            .map_err(|e| KinforgeError::Storage(e.to_string()))?,
        additional_parent_id: additional_parent_str
            .as_deref()
            .map(PersonId::from_str)
            .transpose()
            .map_err(|e| KinforgeError::Storage(e.to_string()))?,
        event_type,
        date,
        place_id,
        notes,
        description,
    })
}

type CitationRow = (
    String,
    String,
    String,
    Option<String>,
    String,
    Option<String>,
);

fn assemble_citation(
    (id_str, sid_str, eid_str, page, conf_str, notes): CitationRow,
) -> KinforgeResult<Citation> {
    let cid = CitationId::from_str(&id_str).map_err(|e| KinforgeError::Storage(e.to_string()))?;
    let sid = SourceId::from_str(&sid_str).map_err(|e| KinforgeError::Storage(e.to_string()))?;
    let eid = EventId::from_str(&eid_str).map_err(|e| KinforgeError::Storage(e.to_string()))?;
    let confidence: ConfidenceLevel = conf_str
        .parse::<ConfidenceLevel>()
        .map_err(|e| KinforgeError::Storage(e.to_string()))?;
    Ok(Citation {
        id: cid,
        source_id: sid,
        event_id: eid,
        page,
        confidence,
        notes,
    })
}

fn assemble_relationship(
    (id_str, rt_str, p1_str, p2_str, notes): (String, String, String, String, Option<String>),
) -> KinforgeResult<Relationship> {
    let rid =
        RelationshipId::from_str(&id_str).map_err(|e| KinforgeError::Storage(e.to_string()))?;
    let p1 = PersonId::from_str(&p1_str).map_err(|e| KinforgeError::Storage(e.to_string()))?;
    let p2 = PersonId::from_str(&p2_str).map_err(|e| KinforgeError::Storage(e.to_string()))?;
    let rel_type: RelationshipType = rt_str
        .parse()
        .map_err(|e: KinforgeError| KinforgeError::Storage(e.to_string()))?;
    Ok(Relationship {
        id: rid,
        rel_type,
        person1_id: p1,
        person2_id: p2,
        notes,
    })
}

fn decompose_date(date: &Option<EventDate>) -> (Option<String>, Option<String>, Option<String>) {
    match date {
        Some(d) => (Some(d.kind_str().to_string()), d.date_str(), d.date2_str()),
        None => (None, None, None),
    }
}

// ── Stats ──────────────────────────────────────────────────────────────────────

pub struct DatabaseStats {
    pub people: u64,
    pub events: u64,
    pub sources: u64,
    pub citations: u64,
    pub relationships: u64,
    pub places: u64,
}

// ── Tests ──────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    fn make_db() -> Database {
        Database::open_in_memory().unwrap()
    }

    fn make_person(given: &str, surname: &str, sex: Sex) -> Person {
        let mut p = Person::new(sex);
        p.names.push(PersonName {
            given: Some(given.to_string()),
            surname: Some(surname.to_string()),
            name_type: NameType::Birth,
            prefix: None,
            suffix: None,
        });
        p
    }

    #[test]
    fn bulk_people_hydration_preserves_order_variants_notes_and_unnamed() {
        let db = make_db();
        let mut p = make_person("Ada", "West", Sex::Female);
        p.notes = Some("Original notes".into());
        let mut variant = p.names[0].clone();
        variant.name_type = NameType::Married;
        variant.surname = Some("North".into());
        variant.prefix = Some("Dr".into());
        p.names.push(variant);
        let unnamed = Person::new(Sex::Unknown);
        let q = make_person("John", "West", Sex::Male);
        let expected = vec![p, unnamed, q];
        for person in &expected {
            db.insert_person(person).unwrap();
        }
        assert_eq!(db.list_people().unwrap(), expected);
        for person in &expected {
            assert_eq!(db.get_person(&person.id).unwrap(), *person);
        }
        let mut changed = expected[0].clone();
        changed.names.reverse();
        db.update_person(&changed).unwrap();
        assert_eq!(db.list_people().unwrap()[0], changed);
        db.delete_person(&expected[1].id).unwrap();
        assert_eq!(
            db.list_people().unwrap(),
            vec![changed, expected[2].clone()]
        );
    }

    #[test]
    #[ignore = "Synthetic 10000-person performance qualification; run explicitly"]
    fn benchmark_people_hydration_and_literal_search() {
        use std::time::Instant;
        let db = make_db();
        let expected: Vec<_> = (0..10_000)
            .map(|i| {
                let mut p = make_person(&format!("Given{i:05}"), "Common", Sex::Unknown);
                let mut alias = p.names[0].clone();
                alias.name_type = NameType::AlsoKnownAs;
                alias.surname = Some(format!("Alias{i:05}"));
                p.names.push(alias);
                p
            })
            .collect();
        db.atomic(|| {
            for person in &expected {
                db.insert_person(person)?;
            }
            Ok(())
        })
        .unwrap();
        // Compare with the old path using the same ordered ids and get_person.
        let mut stmt = db
            .conn
            .prepare("SELECT id FROM people ORDER BY rowid")
            .unwrap();
        let ids: Vec<String> = stmt
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        let start = Instant::now();
        let old: Vec<_> = ids
            .iter()
            .map(|id| db.get_person(&PersonId::from_str(id).unwrap()).unwrap())
            .collect();
        let old_ms = start.elapsed().as_secs_f64() * 1000.;
        let start = Instant::now();
        let new = db.list_people().unwrap();
        let new_ms = start.elapsed().as_secs_f64() * 1000.;
        assert_eq!(old, expected);
        assert_eq!(new, expected);
        let start = Instant::now();
        let hits = db.search_people("Alias09999 Given09999").unwrap();
        let search_ms = start.elapsed().as_secs_f64() * 1000.;
        assert_eq!(hits, vec![expected[9999].clone()]);
        println!("10000 people, 20000 recorded names; old hydration {old_ms:.2} ms, joined hydration {new_ms:.2} ms, selective literal search {search_ms:.2} ms; exact result equality");
    }

    #[test]
    fn broad_name_search_hydrates_every_batch_and_preserves_variants() {
        let db = make_db();
        let expected: Vec<_> = (0..1101)
            .map(|i| {
                let mut p = make_person(&format!("Given{i:04}"), "Common", Sex::Unknown);
                let mut alias = p.names[0].clone();
                alias.name_type = NameType::Married;
                alias.surname = Some("Other".into());
                p.names.push(alias);
                p.notes = Some(format!("Notes {i}"));
                p
            })
            .collect();
        db.atomic(|| {
            for p in &expected {
                db.insert_person(p)?;
            }
            Ok(())
        })
        .unwrap();
        assert_eq!(db.search_people("Common").unwrap(), expected);
        assert_eq!(db.search_people("Other").unwrap(), expected);
        assert_eq!(
            db.search_people("Given1100 Common").unwrap(),
            vec![expected[1100].clone()]
        );
        assert!(db.search_people("Common Other").unwrap().is_empty());
    }

    #[test]
    #[ignore = "Synthetic on-disk 25000-person performance qualification; run explicitly"]
    fn benchmark_on_disk_broad_and_selective_search() {
        use std::time::Instant;
        let dir = std::env::temp_dir().join(format!("kinforge-search-bench-{}", Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        struct Cleanup(std::path::PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let cleanup = Cleanup(dir);
        let path = cleanup.0.join("synthetic.db");
        let db = Database::open(&path).unwrap();
        let expected: Vec<_> = (0..25_000)
            .map(|i| {
                let mut p = make_person(&format!("Given{i:05}"), "Common", Sex::Unknown);
                let mut alias = p.names[0].clone();
                alias.name_type = NameType::AlsoKnownAs;
                alias.surname = Some(format!("Alias{i:05}"));
                p.names.push(alias);
                p
            })
            .collect();
        db.atomic(|| {
            for p in &expected {
                db.insert_person(p)?;
            }
            Ok(())
        })
        .unwrap();
        drop(db);
        let db = Database::open(&path).unwrap();
        let start = Instant::now();
        let old: Vec<_> = expected
            .iter()
            .map(|p| db.get_person(&p.id).unwrap())
            .collect();
        let old_ms = start.elapsed().as_secs_f64() * 1000.;
        let start = Instant::now();
        let broad = db.search_people("Common").unwrap();
        let broad_ms = start.elapsed().as_secs_f64() * 1000.;
        let start = Instant::now();
        let selective = db.search_people("Alias24999 Given24999").unwrap();
        let selective_ms = start.elapsed().as_secs_f64() * 1000.;
        assert_eq!(old, expected);
        assert_eq!(broad, expected);
        assert_eq!(selective, vec![expected[24999].clone()]);
        let bytes: u64 = std::fs::read_dir(&cleanup.0)
            .unwrap()
            .map(|entry| entry.unwrap().metadata().unwrap().len())
            .sum();
        println!("25000 people; 50000 recorded names; database files {bytes} bytes; previous hydration only {old_ms:.2} ms; broad search including scan and hydration {broad_ms:.2} ms; selective search {selective_ms:.2} ms; exact equality");
        drop(db);
        std::fs::remove_dir_all(&cleanup.0).unwrap();
    }

    #[test]
    fn fulltext_index_reuses_clean_snapshot_and_invalidates_transactionally() {
        let db = make_db();
        let mut person = make_person("Ada", "West", Sex::Unknown);
        person.notes = Some("oldtoken".into());
        db.insert_person(&person).unwrap();
        assert_eq!(db.search_fulltext("oldtoken").unwrap().len(), 1);
        let changes = db.conn.total_changes();
        assert_eq!(db.search_fulltext("West").unwrap().len(), 1);
        assert_eq!(
            db.conn.total_changes(),
            changes,
            "clean search wrote to database"
        );
        let original = person.clone();
        person.notes = Some("newtoken".into());
        let rolled_back: KinforgeResult<()> = db.atomic(|| {
            db.update_person(&person)?;
            assert_eq!(db.search_fulltext("newtoken")?.len(), 1);
            Err(KinforgeError::Validation("synthetic rollback".into()))
        });
        assert!(rolled_back.is_err());
        assert_eq!(db.get_person(&person.id).unwrap(), original);
        assert_eq!(db.search_fulltext("oldtoken").unwrap().len(), 1);
        assert!(db.search_fulltext("newtoken").unwrap().is_empty());
        db.update_person(&person).unwrap();
        // A bad FTS expression must not commit the partial refresh.
        assert!(db.search_fulltext("\"").is_err());
        let dirty: bool = db
            .conn
            .query_row("SELECT dirty FROM fts_state WHERE id=1", [], |r| r.get(0))
            .unwrap();
        assert!(dirty);
        assert_eq!(db.search_fulltext("newtoken").unwrap().len(), 1);
        assert!(db.search_fulltext("oldtoken").unwrap().is_empty());
        db.delete_person(&person.id).unwrap();
        assert!(db.search_fulltext("West").unwrap().is_empty());
        assert!(db.search_fulltext("newtoken").unwrap().is_empty());
    }

    #[test]
    fn fulltext_pages_cover_every_fragment_without_tie_duplicates() {
        let db = make_db();
        let mut expected = std::collections::HashSet::new();
        db.atomic(|| {
            for i in 0..257 {
                let p = make_person("Common", &format!("Name{i:03}"), Sex::Unknown);
                expected.insert(p.id.as_str());
                db.insert_person(&p)?;
            }
            Ok(())
        })
        .unwrap();
        let first = db.search_fulltext_page("Common", 100, 0).unwrap();
        assert_eq!(first.total, 257);
        assert_eq!(first.results.len(), 100);
        let old = db.search_fulltext("Common").unwrap();
        assert_eq!(
            old.iter().map(|r| &r.entity_id).collect::<Vec<_>>(),
            first
                .results
                .iter()
                .map(|r| &r.entity_id)
                .collect::<Vec<_>>()
        );
        let changes = db.conn.total_changes();
        let mut seen = std::collections::HashSet::new();
        for offset in [0, 100, 200] {
            let page = db.search_fulltext_page("Common", 100, offset).unwrap();
            assert_eq!(page.total, 257);
            assert_eq!(page.offset, offset);
            for hit in page.results {
                assert!(seen.insert(hit.entity_id));
            }
        }
        assert_eq!(seen, expected);
        assert_eq!(db.conn.total_changes(), changes);
        let end = db.search_fulltext_page("Common", 100, 257).unwrap();
        assert_eq!(end.total, 257);
        assert!(end.results.is_empty());
        assert_eq!(
            db.search_fulltext_page("missingtoken", 100, 0)
                .unwrap()
                .total,
            0
        );
        for limit in [0, 1001] {
            assert!(db.search_fulltext_page("Common", limit, 0).is_err());
        }
        assert!(db.search_fulltext_page("Common", 100, u64::MAX).is_err());
    }

    #[test]
    fn fulltext_invalidation_covers_each_indexed_entity() {
        let db = make_db();
        let mut person = make_person("oldname", "Surname", Sex::Unknown);
        db.insert_person(&person).unwrap();
        let mut event = Event::new(EventType::Birth, person.id.clone());
        event.notes = Some("oldevent".into());
        event.description = Some("olddescription".into());
        let mut source = Source::new("oldsource");
        source.author = Some("oldauthor".into());
        source.notes = Some("oldnote".into());
        let mut place = Place::new("oldplace");
        db.insert_event(&event).unwrap();
        db.insert_source(&source).unwrap();
        db.insert_place(&place).unwrap();
        for token in [
            "oldname",
            "oldevent",
            "olddescription",
            "oldsource",
            "oldauthor",
            "oldnote",
            "oldplace",
        ] {
            assert_eq!(db.search_fulltext(token).unwrap().len(), 1, "{token}");
        }
        person.names[0].given = Some("newname".into());
        db.update_person(&person).unwrap();
        assert!(db.search_fulltext("oldname").unwrap().is_empty());
        assert_eq!(db.search_fulltext("newname").unwrap().len(), 1);
        event.notes = Some("newevent".into());
        event.description = Some("newdescription".into());
        db.update_event(&event).unwrap();
        assert!(db.search_fulltext("oldevent").unwrap().is_empty());
        assert!(db.search_fulltext("olddescription").unwrap().is_empty());
        assert_eq!(db.search_fulltext("newdescription").unwrap().len(), 1);
        source.title = "newsource".into();
        source.author = Some("newauthor".into());
        source.notes = Some("newnote".into());
        db.update_source(&source).unwrap();
        assert!(db.search_fulltext("oldauthor").unwrap().is_empty());
        assert!(db.search_fulltext("oldnote").unwrap().is_empty());
        assert_eq!(db.search_fulltext("newsource").unwrap().len(), 1);
        place.name = "newplace".into();
        db.update_place(&place).unwrap();
        assert!(db.search_fulltext("oldplace").unwrap().is_empty());
        assert_eq!(db.search_fulltext("newplace").unwrap().len(), 1);
        db.delete_person(&person.id).unwrap();
        assert!(db.search_fulltext("newevent").unwrap().is_empty());
        assert!(db.search_fulltext("newname").unwrap().is_empty());
        db.delete_source(&source.id).unwrap();
        assert!(db.search_fulltext("newsource").unwrap().is_empty());
        db.delete_place(&place.id).unwrap();
        assert!(db.search_fulltext("newplace").unwrap().is_empty());
    }

    #[test]
    fn fulltext_changes_across_connections_and_reopen_remain_visible() {
        let dir = std::env::temp_dir().join(format!("kinforge-fts-{}", Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        struct Cleanup(std::path::PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let cleanup = Cleanup(dir);
        let path = cleanup.0.join("synthetic.db");
        let reader = Database::open(&path).unwrap();
        let writer = Database::open(&path).unwrap();
        let mut person = make_person("firsttoken", "Surname", Sex::Unknown);
        writer.insert_person(&person).unwrap();
        assert_eq!(reader.search_fulltext("firsttoken").unwrap().len(), 1);
        person.names[0].given = Some("secondtoken".into());
        writer.update_person(&person).unwrap();
        assert!(reader.search_fulltext("firsttoken").unwrap().is_empty());
        assert_eq!(
            reader.search_fulltext("secondtoken").unwrap()[0].entity_id,
            person.id.as_str()
        );
        drop(reader);
        let reader = Database::open(&path).unwrap();
        let changes = reader.conn.total_changes();
        assert_eq!(reader.search_fulltext("secondtoken").unwrap().len(), 1);
        assert_eq!(reader.conn.total_changes(), changes);
        writer.delete_person(&person.id).unwrap();
        assert!(reader.search_fulltext("secondtoken").unwrap().is_empty());
        drop(reader);
        drop(writer);
        std::fs::remove_dir_all(&cleanup.0).unwrap();
    }

    #[test]
    #[ignore = "Synthetic full-text index performance qualification; run explicitly"]
    fn benchmark_fulltext_reuse() {
        use std::time::Instant;
        let db = make_db();
        db.atomic(|| {
            for i in 0..10_000 {
                let mut person = make_person(&format!("Given{i:05}"), "Common", Sex::Unknown);
                person.notes = Some(format!("Research note for unique{i:05}"));
                db.insert_person(&person)?;
            }
            Ok(())
        })
        .unwrap();
        let start = Instant::now();
        let first = db.search_fulltext("unique09999").unwrap();
        let first_ms = start.elapsed().as_secs_f64() * 1000.;
        assert_eq!(first.len(), 1);
        let changes = db.conn.total_changes();
        let start = Instant::now();
        for _ in 0..100 {
            let result = db.search_fulltext("unique09999").unwrap();
            assert_eq!(result.len(), 1);
            assert_eq!(result[0].entity_id, first[0].entity_id);
            assert_eq!(result[0].snippet, first[0].snippet);
        }
        let reuse_ms = start.elapsed().as_secs_f64() * 1000. / 100.;
        assert_eq!(db.conn.total_changes(), changes);
        let start = Instant::now();
        for _ in 0..5 {
            db.rebuild_fts_index().unwrap();
            let result = db.search_fulltext("unique09999").unwrap();
            assert_eq!(result[0].entity_id, first[0].entity_id);
        }
        let rebuild_ms = start.elapsed().as_secs_f64() * 1000. / 5.;
        println!("10000 people; 20000 indexed fragments; first dirty search {first_ms:.3} ms; 100 clean searches mean {reuse_ms:.3} ms; 5 forced rebuild searches mean {rebuild_ms:.3} ms; clean search zero database writes");
    }

    #[test]
    fn schema_eighteen_original_migration_preserves_prior_bytes_and_accepts_larger_file() {
        let db = make_db();
        let old = Media::new("Existing original", MediaType::Document);
        let new = Media::new("Larger original", MediaType::Document);
        db.insert_media(&old).unwrap();
        db.insert_media(&new).unwrap();
        let original = crate::originals::ManagedOriginal::new(
            old.id.clone(),
            "old.txt".into(),
            b"unchanged archival bytes".to_vec(),
        )
        .unwrap();
        db.insert_original(&original).unwrap();
        db.conn.execute_batch("CREATE TABLE managed_originals_v17 (media_id TEXT PRIMARY KEY REFERENCES media(id) ON DELETE CASCADE, filename TEXT NOT NULL, sha256 TEXT NOT NULL CHECK(length(sha256)=64), data BLOB NOT NULL CHECK(length(data)<=33554432)); INSERT INTO managed_originals_v17 SELECT * FROM managed_originals; DROP TABLE managed_originals; ALTER TABLE managed_originals_v17 RENAME TO managed_originals; DROP TABLE person_group_members; DROP TABLE person_groups; DROP TABLE locality_assertions; DROP TABLE repository_holdings; DROP INDEX idx_sources_repository; ALTER TABLE sources DROP COLUMN repository_id; DROP TABLE archival_repositories; DROP INDEX idx_events_place; DROP INDEX idx_places_parent; DROP INDEX idx_places_name; DELETE FROM schema_version WHERE version>=18;").unwrap();
        let large = crate::originals::ManagedOriginal::new(
            new.id.clone(),
            "large.bin".into(),
            vec![42; 33 * 1024 * 1024],
        )
        .unwrap();
        assert!(db.insert_original(&large).is_err());
        run_migrations(&db.conn).unwrap();
        assert_eq!(db.get_original(&old.id).unwrap(), original);
        db.insert_original(&large).unwrap();
        assert_eq!(db.get_original(&new.id).unwrap(), large);
        assert!(db.insert_original(&large).is_err());
        let count: i64 = db
            .conn
            .query_row("SELECT COUNT(*) FROM managed_originals", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 2);
    }

    #[test]
    fn fulltext_schema_sixteen_upgrade_rebuilds_stale_derived_data() {
        let db = make_db();
        let person = make_person("actualname", "Surname", Sex::Unknown);
        db.insert_person(&person).unwrap();
        // Construct the exact prior schema by removing only the v17 additions.
        for table in ["people", "person_names", "events", "sources", "places"] {
            for operation in ["INSERT", "UPDATE", "DELETE"] {
                db.conn
                    .execute_batch(&format!("DROP TRIGGER fts_dirty_{table}_{operation}"))
                    .unwrap();
            }
        }
        db.conn.execute_batch("DROP TABLE fts_state; DROP TABLE person_group_members; DROP TABLE person_groups; DROP TABLE locality_assertions; DROP TABLE repository_holdings; DROP INDEX idx_sources_repository; ALTER TABLE sources DROP COLUMN repository_id; DROP TABLE archival_repositories; DROP INDEX idx_events_place; DROP INDEX idx_places_parent; DROP INDEX idx_places_name; DELETE FROM schema_version WHERE version>=17; DELETE FROM fts_index; INSERT INTO fts_index(body,entity_type,entity_id) VALUES('staletoken','person','obsolete');").unwrap();
        run_migrations(&db.conn).unwrap();
        assert!(db.search_fulltext("staletoken").unwrap().is_empty());
        assert_eq!(
            db.search_fulltext("actualname").unwrap()[0].entity_id,
            person.id.as_str()
        );
        assert_eq!(db.get_person(&person.id).unwrap(), person);
    }

    #[test]
    fn dedicated_bookmarks_are_lazy_exact_id_and_distinct_from_named_groups() {
        let db = make_db();
        let a = make_person("Same", "Name", Sex::Unknown);
        let b = make_person("Same", "Name", Sex::Unknown);
        db.insert_person(&a).unwrap();
        db.insert_person(&b).unwrap();
        db.set_person_bookmark(&a.id, false).unwrap();
        assert!(db.list_person_groups().unwrap().is_empty());
        let mut user_group = PersonGroup::new("Bookmarks");
        user_group.members.push(b.id.clone());
        db.insert_person_group(&user_group).unwrap();
        assert!(db.set_person_bookmark(&PersonId::new(), true).is_err());
        assert_eq!(db.list_person_groups().unwrap(), vec![user_group.clone()]);
        db.set_person_bookmark(&a.id, true).unwrap();
        db.set_person_bookmark(&a.id, true).unwrap();
        let groups = db.list_person_groups().unwrap();
        assert_eq!(groups.len(), 2);
        let dedicated = groups.iter().find(|g| g.is_bookmarks()).unwrap();
        assert_eq!(dedicated.members, vec![a.id.clone()]);
        assert!(groups.contains(&user_group));
        assert!(db.rename_person_group(&dedicated.id, "Different").is_err());
        assert!(db.delete_person(&a.id).is_err());
        db.set_person_bookmark(&a.id, false).unwrap();
        assert!(db.delete_empty_person_group(&dedicated.id).is_err());
        assert!(db.list_person_groups().unwrap().contains(&user_group));
        assert_eq!(db.get_person(&a.id).unwrap(), a);
        assert_eq!(db.get_person(&b.id).unwrap(), b);
    }

    #[test]
    fn read_only_existing_library_refuses_writes_and_preserves_journal_mode() {
        let dir = std::env::temp_dir().join(format!("kf-read-only-{}", Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        struct Cleanup(std::path::PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let _cleanup = Cleanup(dir.clone());
        let path = dir.join("library.db");
        let db = Database::open(&path).unwrap();
        let person = make_person("Existing", "Person", Sex::Unknown);
        db.insert_person(&person).unwrap();
        db.conn
            .execute_batch("PRAGMA journal_mode = DELETE;")
            .unwrap();
        drop(db);
        let bytes = std::fs::read(&path).unwrap();
        let reader = Database::open_existing_read_only(&path).unwrap();
        assert!(reader.conn.is_readonly("main").unwrap());
        let mode: String = reader
            .conn
            .query_row("PRAGMA journal_mode", [], |r| r.get(0))
            .unwrap();
        assert_eq!(mode, "delete");
        assert_eq!(
            reader.atomic(|| reader.list_people()).unwrap(),
            vec![person.clone()]
        );
        assert!(reader
            .insert_person(&make_person("Rejected", "Write", Sex::Unknown))
            .is_err());
        assert!(reader.delete_person(&person.id).is_err());
        // Disabling the additional connection guard must not grant write access.
        reader
            .conn
            .execute_batch("PRAGMA query_only = OFF;")
            .unwrap();
        assert!(reader.delete_person(&person.id).is_err());
        drop(reader);
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        assert!(!path.with_extension("db-wal").exists());
        assert!(!path.with_extension("db-journal").exists());
        let missing = dir.join("missing.db");
        assert!(Database::open_existing_read_only(&missing).is_err());
        assert!(!missing.exists());
    }

    #[test]
    fn existing_library_rejects_incomplete_schema_and_orphaned_records_without_repair() {
        let dir =
            std::env::temp_dir().join(format!("kinforge-switch-validation-{}", Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        struct Cleanup(std::path::PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let _cleanup = Cleanup(dir.clone());
        let missing = dir.join("absent.db");
        assert!(Database::open_existing_current(&missing).is_err());
        assert!(!missing.exists());
        for (name, sql) in [
            ("archive", "DROP TABLE managed_originals;"),
            ("trigger", "DROP TRIGGER relationship_no_cycle_insert;"),
            ("index", "DELETE FROM fts_state;"),
            ("orphan", "PRAGMA foreign_keys=OFF; INSERT INTO person_groups(id,name) VALUES('group','Example'); INSERT INTO person_group_members(group_id,person_id) VALUES('group','missing');"),
        ] {
            let path = dir.join(format!("{name}.db"));
            let db = Database::open(&path).unwrap();
            db.conn.execute_batch(sql).unwrap();
            drop(db);
            let before = std::fs::read(&path).unwrap();
            assert!(Database::open_existing_current(&path).is_err(),"{name} must be rejected");
            assert!(Database::open_existing_read_only(&path).is_err(),"{name} must be rejected for preview");
            assert_eq!(std::fs::read(&path).unwrap(),before,"{name} must not be repaired implicitly");
        }
        let good = dir.join("good.db");
        let db = Database::open(&good).unwrap();
        let person = make_person("Valid", "Person", Sex::Unknown);
        db.insert_person(&person).unwrap();
        drop(db);
        assert_eq!(
            Database::open_existing_current(&good)
                .unwrap()
                .list_people()
                .unwrap(),
            vec![person]
        );
    }

    #[test]
    fn person_groups_survive_native_snapshot_restore_and_reopen() {
        let dir = std::env::temp_dir().join(format!("kinforge-group-restore-{}", Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        struct Cleanup(std::path::PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let _cleanup = Cleanup(dir.clone());
        let live = dir.join("source.db");
        let snapshot = dir.join("snapshot.db");
        let restored = dir.join("restored.db");
        let db = Database::open(&live).unwrap();
        let a = make_person("Same", "Name", Sex::Unknown);
        let b = make_person("Same", "Name", Sex::Unknown);
        db.insert_person(&a).unwrap();
        db.insert_person(&b).unwrap();
        let mut group = PersonGroup::new("Review");
        group.members.push(b.id.clone());
        db.insert_person_group(&group).unwrap();
        crate::backup::snapshot_file(&live, &snapshot).unwrap();
        crate::backup::verify_snapshot(&snapshot).unwrap();
        crate::backup::restore_to_new_file(&snapshot, &restored).unwrap();
        let recovered = Database::open(&restored).unwrap();
        assert_eq!(recovered.list_person_groups().unwrap(), vec![group.clone()]);
        assert_eq!(recovered.get_person(&a.id).unwrap(), a);
        assert_eq!(recovered.get_person(&b.id).unwrap(), b);
        drop(recovered);
        assert_eq!(
            Database::open(&restored)
                .unwrap()
                .list_person_groups()
                .unwrap(),
            vec![group]
        );
    }

    #[test]
    fn migration_guard_holds_writer_reservation_and_rejects_without_schema_change() {
        let dir = std::env::temp_dir().join(format!("kf-migration-guard-{}", Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        struct Cleanup(std::path::PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let _cleanup = Cleanup(dir.clone());
        let path = dir.join("family.db");
        let db = Database::open(&path).unwrap();
        db.conn.execute_batch("DROP TABLE locality_assertions; DROP TABLE repository_holdings; DROP INDEX idx_sources_repository; ALTER TABLE sources DROP COLUMN repository_id; DROP TABLE archival_repositories; DROP INDEX idx_events_place; DROP INDEX idx_places_parent; DROP INDEX idx_places_name; DELETE FROM schema_version WHERE version>=20;").unwrap();
        let competitor =
            crate::open_file_connection(&path, rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE)
                .unwrap();
        competitor.busy_timeout(std::time::Duration::ZERO).unwrap();
        let result = Database::open_with_migration_guard(&path, |version| {
            assert_eq!(version, 19);
            assert_eq!(crate::migrations::schema_version(&competitor).unwrap(), 19);
            let error = competitor.execute_batch("BEGIN IMMEDIATE").unwrap_err();
            assert_eq!(
                error.sqlite_error_code(),
                Some(rusqlite::ErrorCode::DatabaseBusy)
            );
            Err(KinforgeError::Validation(
                "Synthetic recovery refusal".into(),
            ))
        });
        assert!(
            matches!(result, Err(KinforgeError::Validation(s)) if s=="Synthetic recovery refusal")
        );
        assert_eq!(crate::migrations::schema_version(&competitor).unwrap(), 19);
        competitor
            .execute_batch("BEGIN IMMEDIATE; ROLLBACK;")
            .unwrap();
        let migrated = Database::open_with_migration_guard(&path, |version| {
            assert_eq!(version, 19);
            assert_eq!(
                competitor
                    .execute_batch("BEGIN IMMEDIATE")
                    .unwrap_err()
                    .sqlite_error_code(),
                Some(rusqlite::ErrorCode::DatabaseBusy)
            );
            Ok(())
        })
        .unwrap();
        assert_eq!(
            crate::migrations::schema_version(&migrated.conn).unwrap(),
            crate::migrations::CURRENT_SCHEMA_VERSION
        );
        Database::open_with_migration_guard(&path, |_| {
            panic!("Current schema must not repeat recovery")
        })
        .unwrap();
    }

    #[test]
    fn locality_index_migration_preserves_records_and_rolls_back_on_conflict() {
        let db = make_db();
        let region = Place::new("Region");
        let mut town = Place::new("Town");
        town.parent_id = Some(region.id.clone());
        let other = Place::new("Town");
        for place in [&region, &town, &other] {
            db.insert_place(place).unwrap();
        }
        let person = make_person("Synthetic", "Resident", Sex::Unknown);
        db.insert_person(&person).unwrap();
        let mut event = Event::new(EventType::Birth, person.id.clone());
        event.place_id = Some(town.id.clone());
        event.notes = Some("Verbatim register".into());
        db.insert_event(&event).unwrap();
        let jurisdiction = JurisdictionRecord {
            id: JurisdictionId::new(),
            place_id: town.id.clone(),
            from: kinforge_core::calendar::CivilDate::parse_iso("1800-01-01").unwrap(),
            to: kinforge_core::calendar::CivilDate::parse_iso("1900-01-01").unwrap(),
            category: "Civil".into(),
            name: "District".into(),
            provenance: "Register, page 3".into(),
        };
        db.insert_jurisdiction(&jurisdiction).unwrap();
        let places = db.list_places().unwrap();
        db.conn.execute_batch("DROP TABLE locality_assertions; DROP TABLE repository_holdings; DROP INDEX idx_sources_repository; ALTER TABLE sources DROP COLUMN repository_id; DROP TABLE archival_repositories; DROP INDEX idx_events_place; DROP INDEX idx_places_parent; DROP INDEX idx_places_name; DELETE FROM schema_version WHERE version>=20; CREATE INDEX idx_places_parent ON places(name);").unwrap();
        assert_eq!(crate::migrations::schema_version(&db.conn).unwrap(), 19);
        assert!(run_migrations(&db.conn).is_err());
        assert_eq!(crate::migrations::schema_version(&db.conn).unwrap(), 19);
        let count: i64 = db.conn.query_row("SELECT COUNT(*) FROM sqlite_master WHERE type='index' AND name IN ('idx_events_place','idx_places_name')", [], |r| r.get(0)).unwrap();
        assert_eq!(count, 0);
        db.conn
            .execute_batch("DROP INDEX idx_places_parent")
            .unwrap();
        run_migrations(&db.conn).unwrap();
        run_migrations(&db.conn).unwrap();
        assert_eq!(crate::migrations::schema_version(&db.conn).unwrap(), 23);
        assert_eq!(db.list_places().unwrap(), places);
        assert_eq!(db.get_person(&person.id).unwrap(), person);
        assert_eq!(db.list_events_for_place(&town.id).unwrap(), vec![event]);
        assert_eq!(
            db.list_child_places(&region.id).unwrap(),
            vec![town.clone()]
        );
        assert_eq!(
            db.list_jurisdictions_for_place(&town.id).unwrap(),
            vec![jurisdiction]
        );
        assert!(db
            .list_jurisdictions_for_place(&other.id)
            .unwrap()
            .is_empty());
        assert!(db.list_events_for_place(&other.id).unwrap().is_empty());
        assert!(db.list_places_with_exact_name("town").unwrap().is_empty());
        let same = db.list_places_with_exact_name("Town").unwrap();
        assert_eq!(same.len(), 2);
        assert!(same.contains(&town) && same.contains(&other));
        for (sql, param, index) in [
            (
                "EXPLAIN QUERY PLAN SELECT id FROM events WHERE place_id=?1 ORDER BY rowid",
                town.id.as_str(),
                "idx_events_place",
            ),
            (
                "EXPLAIN QUERY PLAN SELECT id FROM places WHERE parent_id=?1",
                region.id.as_str(),
                "idx_places_parent",
            ),
            (
                "EXPLAIN QUERY PLAN SELECT id FROM places WHERE name=?1",
                town.name.clone(),
                "idx_places_name",
            ),
            (
                "EXPLAIN QUERY PLAN SELECT id FROM jurisdictions WHERE place_id=?1",
                town.id.as_str(),
                "jurisdictions_place",
            ),
        ] {
            let plan: String = db
                .conn
                .query_row(sql, params![param], |r| r.get(3))
                .unwrap();
            assert!(plan.contains(index), "Unexpected plan: {plan}");
        }
    }

    #[test]
    #[ignore = "Synthetic large-locality benchmark; run explicitly"]
    fn benchmark_scoped_locality_retrieval_preserves_exact_records() {
        let db = make_db();
        let region = Place::new("Region");
        let mut selected = Place::new("Selected");
        selected.parent_id = Some(region.id.clone());
        let person = make_person("Synthetic", "Resident", Sex::Unknown);
        let mut child = Place::new("Child");
        child.parent_id = Some(selected.id.clone());
        let mut event = Event::new(EventType::Birth, person.id.clone());
        event.place_id = Some(selected.id.clone());
        let evidence = JurisdictionRecord {
            id: JurisdictionId::new(),
            place_id: selected.id.clone(),
            from: kinforge_core::calendar::CivilDate::parse_iso("1800-01-01").unwrap(),
            to: kinforge_core::calendar::CivilDate::parse_iso("1900-01-01").unwrap(),
            category: "Civil".into(),
            name: "District".into(),
            provenance: "Synthetic register".into(),
        };
        db.atomic(|| {
            for p in [&region, &selected, &child] {
                db.insert_place(p)?;
            }
            db.insert_person(&person)?;
            db.insert_event(&event)?;
            db.insert_jurisdiction(&evidence)?;
            for i in 0..20000 {
                let mut place = Place::new(format!("Unrelated {i}"));
                place.parent_id = Some(region.id.clone());
                db.insert_place(&place)?;
                let mut other = Event::new(EventType::Residence, person.id.clone());
                other.place_id = Some(place.id.clone());
                db.insert_event(&other)?;
                let mut jurisdiction = evidence.clone();
                jurisdiction.id = JurisdictionId::new();
                jurisdiction.place_id = place.id.clone();
                db.insert_jurisdiction(&jurisdiction)?;
            }
            Ok(())
        })
        .unwrap();
        let before = db.change_token().unwrap();
        let t = std::time::Instant::now();
        let places = db.list_places().unwrap();
        let children: Vec<_> = places
            .iter()
            .filter(|p| p.parent_id.as_ref() == Some(&selected.id))
            .cloned()
            .collect();
        let same: Vec<_> = places
            .into_iter()
            .filter(|p| p.name == selected.name)
            .collect();
        let events: Vec<_> = db
            .list_all_events()
            .unwrap()
            .into_iter()
            .filter(|e| e.place_id.as_ref() == Some(&selected.id))
            .collect();
        let jurisdictions: Vec<_> = db
            .list_jurisdictions()
            .unwrap()
            .into_iter()
            .filter(|r| r.place_id == selected.id)
            .collect();
        let scan = t.elapsed();
        let t = std::time::Instant::now();
        let scoped = (
            db.list_child_places(&selected.id).unwrap(),
            db.list_places_with_exact_name(&selected.name).unwrap(),
            db.list_events_for_place(&selected.id).unwrap(),
            db.list_jurisdictions_for_place(&selected.id).unwrap(),
        );
        let indexed = t.elapsed();
        assert_eq!(scoped, (children, same, events, jurisdictions));
        assert_eq!(
            scoped,
            (vec![child], vec![selected], vec![event], vec![evidence])
        );
        assert_eq!(db.change_token().unwrap(), before);
        println!("20003 places, 20001 events and 20001 jurisdictions: scan={scan:?}, indexed={indexed:?}");
    }

    #[test]
    fn person_groups_migrate_preserve_records_and_guard_member_deletion() {
        let db = make_db();
        let a = make_person("Same", "Name", Sex::Unknown);
        let b = make_person("Same", "Name", Sex::Unknown);
        db.insert_person(&a).unwrap();
        db.insert_person(&b).unwrap();
        // Reconstruct v18 only on an isolated in-memory fixture.
        db.conn.execute_batch("DROP TABLE person_group_members; DROP TABLE person_groups; DROP TABLE locality_assertions; DROP TABLE repository_holdings; DROP INDEX idx_sources_repository; ALTER TABLE sources DROP COLUMN repository_id; DROP TABLE archival_repositories; DROP INDEX idx_events_place; DROP INDEX idx_places_parent; DROP INDEX idx_places_name; DELETE FROM schema_version WHERE version>=19;").unwrap();
        run_migrations(&db.conn).unwrap();
        assert_eq!(db.get_person(&a.id).unwrap(), a);
        assert_eq!(db.get_person(&b.id).unwrap(), b);
        assert!(db.list_person_groups().unwrap().is_empty());
        let mut group = PersonGroup::new("Bookmarks");
        group.members.push(a.id.clone());
        db.insert_person_group(&group).unwrap();
        assert_eq!(db.list_person_groups().unwrap(), vec![group.clone()]);
        assert!(db.delete_person(&a.id).is_err());
        assert!(db.delete_empty_person_group(&group.id).is_err());
        assert_eq!(db.get_person(&a.id).unwrap(), a);
        db.set_person_group_member(&group.id, &a.id, true).unwrap();
        assert_eq!(db.list_person_groups().unwrap(), vec![group.clone()]);
        let mut invalid = PersonGroup::new("Invalid");
        invalid.members = vec![a.id.clone(), PersonId::new()];
        assert!(db.insert_person_group(&invalid).is_err());
        invalid.members = vec![a.id.clone(), a.id.clone()];
        assert!(db.insert_person_group(&invalid).is_err());
        assert_eq!(db.list_person_groups().unwrap(), vec![group.clone()]);
        db.rename_person_group(&group.id, "Reviewed").unwrap();
        db.set_person_group_member(&group.id, &a.id, false).unwrap();
        db.delete_empty_person_group(&group.id).unwrap();
        db.delete_person(&a.id).unwrap();
        assert_eq!(db.get_person(&b.id).unwrap(), b);
        assert!(db.list_person_groups().unwrap().is_empty());
    }

    #[test]
    fn test_person_roundtrip() {
        let db = make_db();
        let person = make_person("John", "Smith", Sex::Male);
        db.insert_person(&person).unwrap();
        let fetched = db.get_person(&person.id).unwrap();
        assert_eq!(fetched.id, person.id);
        assert_eq!(fetched.sex, Sex::Male);
        assert_eq!(fetched.names[0].given, Some("John".to_string()));
        assert_eq!(fetched.names[0].surname, Some("Smith".to_string()));
    }

    #[test]
    fn test_person_update() {
        let db = make_db();
        let mut person = make_person("Jane", "Doe", Sex::Female);
        db.insert_person(&person).unwrap();

        person.notes = Some("Updated notes".to_string());
        person.names[0].given = Some("Janet".to_string());
        db.update_person(&person).unwrap();

        let fetched = db.get_person(&person.id).unwrap();
        assert_eq!(fetched.notes, Some("Updated notes".to_string()));
        assert_eq!(fetched.names[0].given, Some("Janet".to_string()));
    }

    #[test]
    fn test_person_delete() {
        let db = make_db();
        let person = make_person("Tom", "Jones", Sex::Male);
        db.insert_person(&person).unwrap();
        db.delete_person(&person.id).unwrap();
        assert!(db.get_person(&person.id).is_err());
    }

    #[test]
    fn test_person_delete_cascades_events() {
        let db = make_db();
        let person = make_person("Tom", "Jones", Sex::Male);
        db.insert_person(&person).unwrap();
        let event = Event::new(EventType::Birth, person.id.clone());
        db.insert_event(&event).unwrap();
        db.delete_person(&person.id).unwrap();
        assert!(db.get_event(&event.id).is_err());
    }

    #[test]
    fn test_search_people() {
        let db = make_db();
        db.insert_person(&make_person("Alice", "Anderson", Sex::Female))
            .unwrap();
        db.insert_person(&make_person("Bob", "Baker", Sex::Male))
            .unwrap();
        db.insert_person(&make_person("Alice", "Baker", Sex::Female))
            .unwrap();

        let results = db.search_people("Alice").unwrap();
        assert_eq!(results.len(), 2);

        let results = db.search_people("Baker").unwrap();
        assert_eq!(results.len(), 2);

        let results = db.search_people("Anderson").unwrap();
        assert_eq!(results.len(), 1);
    }

    #[test]
    fn search_literal_unicode_full_names_and_recorded_variants() {
        let db = make_db();
        let mut person = make_person("\u{00c9}lodie", "\u{00d6}berg", Sex::Female);
        person.names.push(PersonName {
            given: Some("Ada".into()),
            surname: Some("O'Neil".into()),
            name_type: NameType::AlsoKnownAs,
            prefix: Some("Dr".into()),
            suffix: Some("Jr".into()),
        });
        person.names.push(person.names[0].clone());
        db.insert_person(&person).unwrap();
        let literal = make_person("A_100%", "Jones", Sex::Unknown);
        db.insert_person(&literal).unwrap();
        let unnamed = Person::new(Sex::Unknown);
        db.insert_person(&unnamed).unwrap();

        for text in [
            "\u{00e9}LODIE \u{00f6}BERG",
            "\u{00d6}BERG \u{00c9}LODIE",
            "Dr Ada O'Neil Jr",
        ] {
            let hits = db.search_people(text).unwrap();
            assert_eq!(hits.len(), 1, "{text}");
            assert_eq!(hits[0].id, person.id);
        }
        assert!(db.search_people("Elodie").unwrap().is_empty());
        assert!(db.search_people("Ada \u{00d6}berg").unwrap().is_empty());
        assert_eq!(db.search_people("%").unwrap()[0].id, literal.id);
        assert_eq!(db.search_people("_").unwrap()[0].id, literal.id);
        assert_eq!(db.search_people("  ").unwrap().len(), 3);
        assert_eq!(db.get_person(&person.id).unwrap(), person);
    }

    #[test]
    fn test_event_roundtrip() {
        let db = make_db();
        let person = make_person("Eva", "Green", Sex::Female);
        db.insert_person(&person).unwrap();

        let mut event = Event::new(EventType::Birth, person.id.clone());
        event.notes = Some("Hospital birth".to_string());
        db.insert_event(&event).unwrap();

        let fetched = db.get_event(&event.id).unwrap();
        assert_eq!(fetched.event_type, EventType::Birth);
        assert_eq!(fetched.notes, Some("Hospital birth".to_string()));
    }

    #[test]
    fn test_event_with_date() {
        use kinforge_core::calendar::CivilDate;
        let db = make_db();
        let person = make_person("Bob", "Hope", Sex::Male);
        db.insert_person(&person).unwrap();

        let d = CivilDate::from_ymd_opt(1903, 5, 29).unwrap();
        let mut event = Event::new(EventType::Birth, person.id.clone());
        event.date = Some(EventDate::Exact(d));
        db.insert_event(&event).unwrap();

        let fetched = db.get_event(&event.id).unwrap();
        match fetched.date {
            Some(EventDate::Exact(fd)) => assert_eq!(fd, d),
            _ => panic!("Expected Exact date"),
        }
    }

    #[test]
    fn test_event_delete() {
        let db = make_db();
        let person = make_person("Test", "Person", Sex::Unknown);
        db.insert_person(&person).unwrap();
        let event = Event::new(EventType::Death, person.id.clone());
        db.insert_event(&event).unwrap();
        db.delete_event(&event.id).unwrap();
        assert!(db.get_event(&event.id).is_err());
    }

    #[test]
    fn test_relationship_roundtrip() {
        let db = make_db();
        let parent = make_person("Father", "Smith", Sex::Male);
        let child = make_person("Child", "Smith", Sex::Female);
        db.insert_person(&parent).unwrap();
        db.insert_person(&child).unwrap();

        let rel = Relationship::new(
            RelationshipType::ParentChild,
            parent.id.clone(),
            child.id.clone(),
        );
        db.insert_relationship(&rel).unwrap();

        let fetched = db.get_relationship(&rel.id).unwrap();
        assert_eq!(fetched.rel_type, RelationshipType::ParentChild);
        assert_eq!(fetched.person1_id, parent.id);
        assert_eq!(fetched.person2_id, child.id);
    }

    #[test]
    fn test_relationship_delete() {
        let db = make_db();
        let p1 = make_person("A", "X", Sex::Male);
        let p2 = make_person("B", "X", Sex::Female);
        db.insert_person(&p1).unwrap();
        db.insert_person(&p2).unwrap();
        let rel = Relationship::new(RelationshipType::Spouse, p1.id.clone(), p2.id.clone());
        db.insert_relationship(&rel).unwrap();
        db.delete_relationship(&rel.id).unwrap();
        assert!(db.get_relationship(&rel.id).is_err());
    }

    #[test]
    fn test_source_roundtrip() {
        let db = make_db();
        let mut source = Source::new("1900 US Census");
        source.author = Some("US Bureau of the Census".to_string());
        source.year = Some(1900);
        db.insert_source(&source).unwrap();

        let fetched = db.get_source(&source.id).unwrap();
        assert_eq!(fetched.title, "1900 US Census");
        assert_eq!(fetched.year, Some(1900));
    }

    #[test]
    fn test_source_update_and_delete() {
        let db = make_db();
        let mut source = Source::new("Draft Title");
        db.insert_source(&source).unwrap();
        source.title = "Final Title".to_string();
        db.update_source(&source).unwrap();
        let fetched = db.get_source(&source.id).unwrap();
        assert_eq!(fetched.title, "Final Title");
        db.delete_source(&source.id).unwrap();
        assert!(db.get_source(&source.id).is_err());
    }

    #[test]
    fn test_citation_roundtrip() {
        let db = make_db();
        let person = make_person("Ann", "Lee", Sex::Female);
        db.insert_person(&person).unwrap();
        let event = Event::new(EventType::Birth, person.id.clone());
        db.insert_event(&event).unwrap();
        let source = Source::new("Vital Records");
        db.insert_source(&source).unwrap();

        let mut cit = Citation::new(source.id.clone(), event.id.clone());
        cit.page = Some("p.42".to_string());
        cit.confidence = ConfidenceLevel::Primary;
        db.insert_citation(&cit).unwrap();

        let fetched = db.get_citation(&cit.id).unwrap();
        assert_eq!(fetched.page, Some("p.42".to_string()));
        assert_eq!(fetched.confidence, ConfidenceLevel::Primary);
    }

    #[test]
    fn test_stats() {
        let db = make_db();
        let p = make_person("Stan", "Lee", Sex::Male);
        db.insert_person(&p).unwrap();
        let e = Event::new(EventType::Birth, p.id.clone());
        db.insert_event(&e).unwrap();

        let stats = db.stats().unwrap();
        assert_eq!(stats.people, 1);
        assert_eq!(stats.events, 1);
    }

    #[test]
    fn test_list_people_multiple() {
        let db = make_db();
        for i in 0..5 {
            db.insert_person(&make_person(&format!("Person{}", i), "Test", Sex::Unknown))
                .unwrap();
        }
        assert_eq!(db.list_people().unwrap().len(), 5);
    }
}

#[cfg(test)]
mod transaction_safety_tests {
    use super::*;

    #[test]
    fn nested_success_is_rolled_back_on_outer_error() {
        let db = Database::open_in_memory().unwrap();
        let p = Person::new(Sex::Unknown);
        let result: KinforgeResult<()> = db.atomic(|| {
            db.insert_person(&p)?;
            Err(KinforgeError::Validation("simulated failure".into()))
        });
        assert!(result.is_err());
        assert!(db.get_person(&p.id).is_err());
        db.insert_person(&p).unwrap();
        assert_eq!(db.list_people().unwrap().len(), 1);
    }

    #[test]
    fn failed_name_update_preserves_original_person() {
        let db = Database::open_in_memory().unwrap();
        let mut p = Person::new(Sex::Unknown);
        p.names.push(PersonName {
            given: Some("Original".into()),
            surname: None,
            name_type: NameType::Birth,
            prefix: None,
            suffix: None,
        });
        db.insert_person(&p).unwrap();
        let before = db.get_person(&p.id).unwrap();
        db.conn
            .execute_batch(
                "CREATE TRIGGER reject_name BEFORE INSERT ON person_names
             BEGIN SELECT RAISE(ABORT, 'simulated failure'); END;",
            )
            .unwrap();
        p.names[0].given = Some("Changed".into());
        p.notes = Some("Changed".into());
        assert!(db.update_person(&p).is_err());
        assert_eq!(db.get_person(&p.id).unwrap(), before);
    }
}

#[cfg(test)]
mod ancestry_and_read_safety_tests {
    use super::*;
    #[test]
    fn ancestry_cycles_rejected_on_insert_and_update() {
        let db = Database::open_in_memory().unwrap();
        let a = Person::new(Sex::Unknown);
        let b = Person::new(Sex::Unknown);
        let c = Person::new(Sex::Unknown);
        for p in [&a, &b, &c] {
            db.insert_person(p).unwrap();
        }
        let ab = Relationship::new(RelationshipType::ParentChild, a.id.clone(), b.id.clone());
        let bc = Relationship::new(RelationshipType::ParentChild, b.id.clone(), c.id.clone());
        db.insert_relationship(&ab).unwrap();
        db.insert_relationship(&bc).unwrap();
        assert!(db
            .insert_relationship(&Relationship::new(
                RelationshipType::ParentChild,
                c.id.clone(),
                a.id.clone()
            ))
            .is_err());
        let mut changed = ab.clone();
        changed.person1_id = c.id.clone();
        assert!(db.update_relationship(&changed).is_err());
        assert_eq!(db.get_relationship(&ab.id).unwrap(), ab);
        // Marriage between cousins and other non-biological edges are not cycles.
        db.insert_relationship(&Relationship::new(
            RelationshipType::Spouse,
            a.id.clone(),
            c.id.clone(),
        ))
        .unwrap();
        assert!(db
            .insert_relationship(&Relationship::new(
                RelationshipType::Spouse,
                a.id.clone(),
                a.id.clone()
            ))
            .is_err());
    }

    #[test]
    fn invalid_stored_values_are_errors_not_new_identifiers() {
        let db = Database::open_in_memory().unwrap();
        let media = Media::new("Scan", MediaType::Document);
        db.insert_media(&media).unwrap();
        db.conn
            .execute("UPDATE media SET id='not-a-uuid'", [])
            .unwrap();
        assert!(db.list_media().is_err());
        let p = Person::new(Sex::Unknown);
        db.insert_person(&p).unwrap();
        let e = Event::new(EventType::Birth, p.id.clone());
        db.insert_event(&e).unwrap();
        db.conn
            .execute(
                "UPDATE events SET date_kind='exact',date_value='not a date'",
                [],
            )
            .unwrap();
        assert!(db.get_event(&e.id).is_err());
    }
}
