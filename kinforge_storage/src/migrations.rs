use rusqlite::{Connection, Transaction, TransactionBehavior};

pub(crate) const CURRENT_SCHEMA_VERSION: i64 = 23;

pub(crate) fn schema_version(conn: &Connection) -> rusqlite::Result<i64> {
    let exists: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='schema_version')",
        [],
        |row| row.get(0),
    )?;
    if !exists {
        return Ok(0);
    }
    conn.query_row(
        "SELECT COALESCE(MAX(version), 0) FROM schema_version",
        [],
        |row| row.get(0),
    )
}

pub fn run_migrations(conn: &Connection) -> rusqlite::Result<()> {
    run_migrations_guarded(conn, |_| Ok(()))
}

/// Run the recovery barrier after acquiring the writer reservation and
/// checking the actual schema version, before any schema changes.
pub(crate) fn run_migrations_guarded(
    conn: &Connection,
    guard: impl FnOnce(i64) -> rusqlite::Result<()>,
) -> rusqlite::Result<()> {
    if schema_version(conn)? > CURRENT_SCHEMA_VERSION {
        return Err(rusqlite::Error::InvalidQuery);
    }
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA foreign_keys = ON;",
    )?;

    let tx = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
    let version = schema_version(&tx)?;
    if version > CURRENT_SCHEMA_VERSION {
        return Err(rusqlite::Error::InvalidQuery);
    }
    if version < CURRENT_SCHEMA_VERSION {
        guard(version)?;
    }
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS schema_version (
            version INTEGER NOT NULL
        );",
    )?;

    if version < 1 {
        tx.execute_batch(MIGRATION_1)?;
        tx.execute("INSERT INTO schema_version (version) VALUES (1)", [])?;
    }

    if version < 2 {
        tx.execute_batch(MIGRATION_2)?;
        tx.execute("INSERT INTO schema_version (version) VALUES (2)", [])?;
    }

    if version < 3 {
        tx.execute_batch(MIGRATION_3)?;
        tx.execute("INSERT INTO schema_version (version) VALUES (3)", [])?;
    }

    if version < 4 {
        tx.execute_batch(MIGRATION_4)?;
        tx.execute("INSERT INTO schema_version (version) VALUES (4)", [])?;
    }

    // Schema 5 recognizes verbatim date_kind values in the existing columns.
    // Do not rewrite previously stored exact dates: their original precision
    // cannot be reconstructed from the database.
    if version < 5 {
        tx.execute("INSERT INTO schema_version (version) VALUES (5)", [])?;
    }

    if version < 6 {
        tx.execute_batch(MIGRATION_6)?;
        tx.execute("INSERT INTO schema_version (version) VALUES (6)", [])?;
    }
    if version < 7 {
        tx.execute_batch(MIGRATION_7)?;
        tx.execute("INSERT INTO schema_version (version) VALUES (7)", [])?;
    }
    if version < 8 {
        tx.execute_batch(MIGRATION_8)?;
        tx.execute("INSERT INTO schema_version (version) VALUES (8)", [])?;
    }
    if version < 9 {
        tx.execute_batch(MIGRATION_9)?;
        tx.execute("INSERT INTO schema_version (version) VALUES (9)", [])?;
    }
    if version < 10 {
        tx.execute_batch(MIGRATION_10)?;
        tx.execute("INSERT INTO schema_version (version) VALUES (10)", [])?;
    }
    if version < 11 {
        tx.execute_batch(MIGRATION_11)?;
        tx.execute("INSERT INTO schema_version (version) VALUES (11)", [])?;
    }
    if version < 12 {
        tx.execute_batch(MIGRATION_12)?;
        tx.execute("INSERT INTO schema_version (version) VALUES (12)", [])?;
    }
    if version < 13 {
        tx.execute_batch(MIGRATION_13)?;
        tx.execute("INSERT INTO schema_version (version) VALUES (13)", [])?;
    }
    // Schema 14 supports optional translation fields in the evidence JSON payload.
    // Older binaries must reject this schema rather than discard unknown fields.
    if version < 14 {
        tx.execute("INSERT INTO schema_version (version) VALUES (14)", [])?;
    }
    if version < 15 {
        tx.execute_batch(
            "CREATE TABLE research_cases (
            id TEXT PRIMARY KEY,
            person_id TEXT NOT NULL REFERENCES people(id) ON DELETE RESTRICT,
            payload TEXT NOT NULL
        ); CREATE INDEX research_cases_person ON research_cases(person_id);",
        )?;
        tx.execute("INSERT INTO schema_version (version) VALUES (15)", [])?;
    }
    if version < 16 {
        tx.execute_batch("CREATE TABLE jurisdictions (id TEXT PRIMARY KEY, place_id TEXT NOT NULL REFERENCES places(id) ON DELETE RESTRICT, payload TEXT NOT NULL); CREATE INDEX jurisdictions_place ON jurisdictions(place_id);")?;
        tx.execute("INSERT INTO schema_version (version) VALUES (16)", [])?;
    }
    if version < 17 {
        tx.execute_batch(
            "CREATE TABLE fts_state (
                id INTEGER PRIMARY KEY CHECK(id = 1),
                dirty INTEGER NOT NULL CHECK(dirty IN (0,1))
             );
             INSERT INTO fts_state(id,dirty) VALUES(1,1);",
        )?;
        // All authoritative indexed tables participate, including cascading
        // deletes and bulk imports. Triggers roll back with the source changes.
        for table in ["people", "person_names", "events", "sources", "places"] {
            for operation in ["INSERT", "UPDATE", "DELETE"] {
                tx.execute_batch(&format!(
                    "CREATE TRIGGER fts_dirty_{table}_{operation}
                     AFTER {operation} ON {table}
                     BEGIN UPDATE fts_state SET dirty=1 WHERE id=1 AND dirty=0; END;"
                ))?;
            }
        }
        tx.execute("INSERT INTO schema_version (version) VALUES (17)", [])?;
    }
    if version < 18 {
        // Preserve every immutable original and its media foreign key. The
        // existing aggregate portable budget is also the new per-file bound.
        tx.execute_batch(&format!(
            "CREATE TABLE managed_originals_v18 (
                media_id TEXT PRIMARY KEY REFERENCES media(id) ON DELETE CASCADE,
                filename TEXT NOT NULL,
                sha256 TEXT NOT NULL CHECK(length(sha256) = 64),
                data BLOB NOT NULL CHECK(length(data) <= {})
             );
             INSERT INTO managed_originals_v18(media_id,filename,sha256,data)
             SELECT media_id,filename,sha256,data FROM managed_originals;",
            crate::originals::MAX_ORIGINAL_BYTES
        ))?;
        let identical: bool = tx.query_row(
            "SELECT (SELECT COUNT(*) FROM managed_originals) =
                    (SELECT COUNT(*) FROM managed_originals_v18)
              AND NOT EXISTS(
                SELECT 1 FROM managed_originals o
                LEFT JOIN managed_originals_v18 n ON n.media_id=o.media_id
                WHERE n.media_id IS NULL OR n.filename<>o.filename
                   OR n.sha256<>o.sha256 OR n.data<>o.data
              )",
            [],
            |r| r.get(0),
        )?;
        if !identical {
            return Err(rusqlite::Error::InvalidQuery);
        }
        tx.execute_batch("DROP TABLE managed_originals; ALTER TABLE managed_originals_v18 RENAME TO managed_originals;")?;
        tx.execute("INSERT INTO schema_version (version) VALUES (18)", [])?;
    }
    if version < 19 {
        tx.execute_batch(
            "CREATE TABLE person_groups (
                id TEXT PRIMARY KEY NOT NULL,
                name TEXT NOT NULL CHECK(length(trim(name)) > 0)
             );
             CREATE TABLE person_group_members (
                group_id TEXT NOT NULL REFERENCES person_groups(id) ON DELETE RESTRICT,
                person_id TEXT NOT NULL REFERENCES people(id) ON DELETE RESTRICT,
                PRIMARY KEY(group_id, person_id)
             );
             CREATE INDEX idx_person_group_members_person ON person_group_members(person_id);",
        )?;
        tx.execute("INSERT INTO schema_version (version) VALUES (19)", [])?;
    }
    if version < 20 {
        // Index-only migration: no historical assertions or recorded locations
        // are rewritten. Creation and version advancement share the transaction.
        tx.execute_batch(
            "CREATE INDEX idx_events_place ON events(place_id);
                          CREATE INDEX idx_places_parent ON places(parent_id);
                          CREATE INDEX idx_places_name ON places(name);",
        )?;
        tx.execute("INSERT INTO schema_version (version) VALUES (20)", [])?;
    }
    if version < 21 {
        tx.execute_batch("CREATE TABLE archival_repositories (id TEXT PRIMARY KEY NOT NULL, payload TEXT NOT NULL);
            ALTER TABLE sources ADD COLUMN repository_id TEXT REFERENCES archival_repositories(id) ON DELETE RESTRICT;
            CREATE INDEX idx_sources_repository ON sources(repository_id);")?;
        tx.execute("INSERT INTO schema_version (version) VALUES (21)", [])?;
    }
    if version < 22 {
        tx.execute_batch(
            "CREATE TABLE repository_holdings (
            source_id TEXT NOT NULL REFERENCES sources(id) ON DELETE CASCADE,
            position INTEGER NOT NULL CHECK(position>=0),
            repository_id TEXT NOT NULL REFERENCES archival_repositories(id) ON DELETE RESTRICT,
            payload TEXT NOT NULL,
            PRIMARY KEY(source_id,position));
            CREATE INDEX idx_holdings_repository ON repository_holdings(repository_id);",
        )?;
        tx.execute("INSERT INTO schema_version (version) VALUES (22)", [])?;
    }
    if version < 23 {
        tx.execute_batch(
            "CREATE TABLE locality_assertions (
            id TEXT PRIMARY KEY NOT NULL,
            place_id TEXT NOT NULL REFERENCES places(id) ON DELETE RESTRICT,
            payload TEXT NOT NULL);
            CREATE INDEX idx_locality_assertions_place ON locality_assertions(place_id);",
        )?;
        tx.execute("INSERT INTO schema_version (version) VALUES (23)", [])?;
    }
    tx.commit()?;
    Ok(())
}

// Preserve custom classifications even when their text matches a built-in type.
const MIGRATION_13: &str = "ALTER TABLE events ADD COLUMN custom_type INTEGER NOT NULL DEFAULT 0 CHECK(custom_type IN (0,1) AND (custom_type = 0 OR partner_id IS NULL));";

const MIGRATION_12: &str = "ALTER TABLE events ADD COLUMN description TEXT;";

const MIGRATION_11: &str = "
ALTER TABLE events ADD COLUMN additional_parent_id TEXT REFERENCES people(id) ON DELETE RESTRICT CHECK(additional_parent_id IS NULL OR (event_type = 'Adoption' AND partner_id IS NOT NULL AND additional_parent_id <> person_id AND additional_parent_id <> partner_id));
CREATE INDEX idx_events_additional_parent ON events(additional_parent_id);
DROP TRIGGER protect_joint_event_person;
CREATE TRIGGER protect_joint_event_person BEFORE DELETE ON people
WHEN EXISTS (SELECT 1 FROM events WHERE partner_id IS NOT NULL AND (person_id = OLD.id OR partner_id = OLD.id OR additional_parent_id = OLD.id))
BEGIN SELECT RAISE(ABORT, 'Remove or reassign joint events before deleting their participants'); END;
";

const MIGRATION_10: &str = "
ALTER TABLE events ADD COLUMN partner_id TEXT REFERENCES people(id) ON DELETE RESTRICT CHECK(partner_id IS NULL OR partner_id <> person_id);
CREATE INDEX idx_events_partner ON events(partner_id);
CREATE TRIGGER protect_joint_event_person BEFORE DELETE ON people
WHEN EXISTS (SELECT 1 FROM events WHERE partner_id IS NOT NULL AND (person_id = OLD.id OR partner_id = OLD.id))
BEGIN SELECT RAISE(ABORT, 'Remove or reassign joint events before deleting their participants'); END;
";

const MIGRATION_1: &str = "
CREATE TABLE IF NOT EXISTS people (
    id      TEXT PRIMARY KEY,
    sex     TEXT NOT NULL DEFAULT 'Unknown',
    notes   TEXT
);

CREATE TABLE IF NOT EXISTS person_names (
    id          TEXT PRIMARY KEY,
    person_id   TEXT NOT NULL REFERENCES people(id) ON DELETE CASCADE,
    name_type   TEXT NOT NULL DEFAULT 'Birth',
    given       TEXT,
    surname     TEXT,
    prefix      TEXT,
    suffix      TEXT,
    sort_order  INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS places (
    id          TEXT PRIMARY KEY,
    name        TEXT NOT NULL,
    latitude    REAL,
    longitude   REAL,
    parent_id   TEXT REFERENCES places(id)
);

CREATE TABLE IF NOT EXISTS events (
    id          TEXT PRIMARY KEY,
    person_id   TEXT NOT NULL REFERENCES people(id) ON DELETE CASCADE,
    event_type  TEXT NOT NULL,
    date_kind   TEXT,
    date_value  TEXT,
    date_value2 TEXT,
    place_id    TEXT REFERENCES places(id),
    notes       TEXT
);

CREATE TABLE IF NOT EXISTS relationships (
    id          TEXT PRIMARY KEY,
    rel_type    TEXT NOT NULL,
    person1_id  TEXT NOT NULL REFERENCES people(id) ON DELETE CASCADE,
    person2_id  TEXT NOT NULL REFERENCES people(id) ON DELETE CASCADE,
    notes       TEXT
);

CREATE TABLE IF NOT EXISTS sources (
    id          TEXT PRIMARY KEY,
    title       TEXT NOT NULL,
    author      TEXT,
    publication TEXT,
    year        INTEGER,
    repository  TEXT,
    notes       TEXT
);

CREATE TABLE IF NOT EXISTS citations (
    id          TEXT PRIMARY KEY,
    source_id   TEXT NOT NULL REFERENCES sources(id) ON DELETE CASCADE,
    event_id    TEXT NOT NULL REFERENCES events(id) ON DELETE CASCADE,
    page        TEXT,
    confidence  TEXT NOT NULL DEFAULT 'Secondary',
    notes       TEXT
);

CREATE INDEX IF NOT EXISTS idx_person_names_person_id ON person_names(person_id);
CREATE INDEX IF NOT EXISTS idx_events_person_id ON events(person_id);
CREATE INDEX IF NOT EXISTS idx_relationships_person1 ON relationships(person1_id);
CREATE INDEX IF NOT EXISTS idx_relationships_person2 ON relationships(person2_id);
CREATE INDEX IF NOT EXISTS idx_citations_event_id ON citations(event_id);
CREATE INDEX IF NOT EXISTS idx_citations_source_id ON citations(source_id);
";

const MIGRATION_2: &str = "
CREATE TABLE IF NOT EXISTS media (
    id          TEXT PRIMARY KEY,
    title       TEXT NOT NULL,
    path        TEXT,
    url         TEXT,
    media_type  TEXT NOT NULL DEFAULT 'Other',
    description TEXT,
    date        TEXT
);

CREATE TABLE IF NOT EXISTS media_links (
    id          TEXT PRIMARY KEY,
    media_id    TEXT NOT NULL REFERENCES media(id) ON DELETE CASCADE,
    entity_type TEXT NOT NULL,
    entity_id   TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_media_links_media_id ON media_links(media_id);
CREATE INDEX IF NOT EXISTS idx_media_links_entity ON media_links(entity_type, entity_id);
";

const MIGRATION_3: &str = "
CREATE VIRTUAL TABLE IF NOT EXISTS fts_index USING fts5(
    body,
    entity_type UNINDEXED,
    entity_id   UNINDEXED,
    tokenize    = 'unicode61'
);
";

const MIGRATION_4: &str = "
CREATE TABLE IF NOT EXISTS research_tasks (
    id          TEXT PRIMARY KEY,
    description TEXT NOT NULL,
    person_id   TEXT REFERENCES people(id) ON DELETE SET NULL,
    priority    TEXT NOT NULL DEFAULT 'Medium',
    status      TEXT NOT NULL DEFAULT 'Pending',
    notes       TEXT,
    created     TEXT NOT NULL,
    updated     TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_tasks_person_id ON research_tasks(person_id);
CREATE INDEX IF NOT EXISTS idx_tasks_status ON research_tasks(status);
";

const MIGRATION_6: &str = "
CREATE TABLE managed_originals (
    media_id TEXT PRIMARY KEY REFERENCES media(id) ON DELETE CASCADE,
    filename TEXT NOT NULL,
    sha256 TEXT NOT NULL CHECK(length(sha256) = 64),
    data BLOB NOT NULL CHECK(length(data) <= 33554432)
);";

// Existing records are preserved, even if they contain historical mistakes.
// UNION (not UNION ALL) guarantees termination even in a previously cyclic graph.
const MIGRATION_7: &str = "
CREATE TRIGGER relationship_no_self_insert
BEFORE INSERT ON relationships WHEN NEW.person1_id = NEW.person2_id
BEGIN SELECT RAISE(ABORT, 'Self relationship'); END;
CREATE TRIGGER relationship_no_self_update
BEFORE UPDATE OF person1_id, person2_id ON relationships WHEN NEW.person1_id = NEW.person2_id
BEGIN SELECT RAISE(ABORT, 'Self relationship'); END;
CREATE TRIGGER relationship_no_cycle_insert
BEFORE INSERT ON relationships
WHEN NEW.rel_type = 'ParentChild'
BEGIN
    SELECT RAISE(ABORT, 'Biological ancestry cycle')
    WHERE EXISTS (
        WITH RECURSIVE descendants(id) AS (
            SELECT NEW.person2_id
            UNION
            SELECT r.person2_id FROM relationships r
            JOIN descendants d ON r.person1_id = d.id
            WHERE r.rel_type = 'ParentChild'
        )
        SELECT 1 FROM descendants WHERE id = NEW.person1_id
    );
END;
CREATE TRIGGER relationship_no_cycle_update
BEFORE UPDATE OF rel_type, person1_id, person2_id ON relationships
WHEN NEW.rel_type = 'ParentChild'
BEGIN
    SELECT RAISE(ABORT, 'Biological ancestry cycle')
    WHERE EXISTS (
        WITH RECURSIVE descendants(id) AS (
            SELECT NEW.person2_id
            UNION
            SELECT r.person2_id FROM relationships r
            JOIN descendants d ON r.person1_id = d.id
            WHERE r.rel_type = 'ParentChild' AND r.id != OLD.id
        )
        SELECT 1 FROM descendants WHERE id = NEW.person1_id
    );
END;
";

// Do not silently cascade-delete evidence when a person or source is removed.
const MIGRATION_8: &str = "
CREATE TABLE evidence_claims (
    id TEXT PRIMARY KEY,
    person_id TEXT NOT NULL REFERENCES people(id) ON DELETE RESTRICT,
    source_id TEXT NOT NULL REFERENCES sources(id) ON DELETE RESTRICT,
    payload TEXT NOT NULL
);
CREATE INDEX evidence_claims_person ON evidence_claims(person_id);
CREATE INDEX evidence_claims_source ON evidence_claims(source_id);
";

// Preserve existing places; prevent new self references and hierarchy loops.
const MIGRATION_9: &str = "
CREATE TRIGGER place_no_cycle_insert
BEFORE INSERT ON places
WHEN NEW.parent_id IS NOT NULL
BEGIN
    SELECT RAISE(ABORT, 'Place hierarchy cycle')
    WHERE EXISTS (
        WITH RECURSIVE ancestors(id) AS (
            SELECT NEW.parent_id
            UNION
            SELECT p.parent_id FROM places p JOIN ancestors a ON p.id=a.id
            WHERE p.parent_id IS NOT NULL
        )
        SELECT 1 FROM ancestors WHERE id=NEW.id
    );
END;
CREATE TRIGGER place_no_cycle_update
BEFORE UPDATE OF parent_id ON places
WHEN NEW.parent_id IS NOT NULL
BEGIN
    SELECT RAISE(ABORT, 'Place hierarchy cycle')
    WHERE EXISTS (
        WITH RECURSIVE ancestors(id) AS (
            SELECT NEW.parent_id
            UNION
            SELECT p.parent_id FROM places p JOIN ancestors a ON p.id=a.id
            WHERE p.parent_id IS NOT NULL
        )
        SELECT 1 FROM ancestors WHERE id=NEW.id
    );
END;
";

#[cfg(test)]
mod safety_tests {
    use super::*;

    #[test]
    fn failed_migration_rolls_back_all_schema_changes() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("CREATE TABLE person_names (id TEXT PRIMARY KEY)")
            .unwrap();
        assert!(run_migrations(&conn).is_err());
        assert_eq!(schema_version(&conn).unwrap(), 0);
        let people_exists: bool = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='people')",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(!people_exists);
    }

    #[test]
    fn version_nine_upgrade_retains_individual_events_and_protects_joint_participants() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("PRAGMA foreign_keys = ON; CREATE TABLE schema_version(version INTEGER NOT NULL); INSERT INTO schema_version VALUES(9);").unwrap();
        for sql in [
            MIGRATION_1,
            MIGRATION_2,
            MIGRATION_3,
            MIGRATION_4,
            MIGRATION_6,
            MIGRATION_7,
            MIGRATION_8,
            MIGRATION_9,
        ] {
            conn.execute_batch(sql).unwrap();
        }
        conn.execute_batch("INSERT INTO people(id) VALUES('p1'),('p2'); INSERT INTO events(id,person_id,event_type,notes) VALUES('e1','p1','Marriage','Original record');").unwrap();
        run_migrations(&conn).unwrap();
        assert_eq!(schema_version(&conn).unwrap(), CURRENT_SCHEMA_VERSION);
        let stored: (String, Option<String>) = conn
            .query_row(
                "SELECT notes,partner_id FROM events WHERE id='e1'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(stored, ("Original record".to_owned(), None));
        assert!(conn
            .execute("UPDATE events SET partner_id='p1' WHERE id='e1'", [])
            .is_err());
        assert!(conn
            .execute("UPDATE events SET partner_id='missing' WHERE id='e1'", [])
            .is_err());
        conn.execute("UPDATE events SET partner_id='p2' WHERE id='e1'", [])
            .unwrap();
        assert!(conn
            .execute("DELETE FROM people WHERE id='p1'", [])
            .is_err());
        assert!(conn
            .execute("DELETE FROM people WHERE id='p2'", [])
            .is_err());
        run_migrations(&conn).unwrap();
        assert_eq!(schema_version(&conn).unwrap(), CURRENT_SCHEMA_VERSION);
    }

    #[test]
    fn future_schema_rejected_without_migration() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("CREATE TABLE schema_version(version INTEGER NOT NULL); INSERT INTO schema_version VALUES(99)").unwrap();
        assert!(run_migrations(&conn).is_err());
        assert_eq!(schema_version(&conn).unwrap(), 99);
    }
}
