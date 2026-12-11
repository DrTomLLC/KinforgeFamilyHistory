# Kinforge Family History — Project Documentation

> **Historical reference (2026-03-28):** The feature and test inventory below describes version 1.14.0, not the current release.
> **Production safety:** Follow the current [README](README.md) and release-specific qualification evidence. This document does not certify readiness for real family data.

---

## Table of Contents

1. [What Is Kinforge?](#what-is-kinforge)
2. [Project Status](#project-status)
3. [Single-User Readiness Checklist](#single-user-readiness-checklist)
4. [How to Build and Install](#how-to-build-and-install)
5. [How to Run Kinforge](#how-to-run-kinforge)
6. [Backup System](#backup-system)
7. [Configuration Reference](#configuration-reference)
8. [Full CLI Command Reference](#full-cli-command-reference)
9. [Data Safety and Migration Policy](#data-safety-and-migration-policy)
10. [Architecture Overview](#architecture-overview)
11. [What Is Not Yet Implemented](#what-is-not-yet-implemented)
12. [Roadmap](#roadmap)

---

## What Is Kinforge?

Kinforge is a local-first, research-grade genealogy program. It stores all data in a SQLite database file on your own machine — no cloud, no telemetry, no subscription required. It is operated from the command line, or via an interactive terminal TUI.

Key design principles:
- **Local-first**: your data never leaves your machine unless you export it
- **Source-citation discipline**: every fact can be linked to a source record with a confidence rating
- **Data protection**: use verified SQLite-native backups, protected recovery points and independently tested restoration. No absolute guarantee against data loss is made.
- **Standard file formats**: import and export GEDCOM 5.5 (the genealogy industry standard) and JSON
- **Research-grade**: full-text search, research task tracking, relationship path finding, narrative reports

---

## Project Status

### Completed and Working

| Area | Status | Tests |
|------|--------|-------|
| Core domain models (Person, Event, Place, Relationship, Source, Citation) | ✅ Complete | — |
| Flexible genealogical dates (exact, approximate, before, after, between) | ✅ Complete | 2 tests |
| SQLite storage with WAL mode and foreign-key constraints | ✅ Complete | 15 unit tests |
| Automatic schema migrations (version-tracked, non-destructive) | ✅ Complete | — |
| Full CRUD for all entity types | ✅ Complete | 24 integration tests |
| Cascade deletes (delete person → events and relationships deleted) | ✅ Complete | tested |
| Validation layer (date ordering, coordinate bounds, self-relationships, etc.) | ✅ Complete | 5 unit tests |
| Backup-on-open system (timestamped `YYYY-MM-DD_HH-MM-SS` copies, auto-prune) | ✅ Complete | 2 unit tests |
| GEDCOM 5.5 export (INDI, FAM, SOUR records) | ✅ Complete | 4 integration tests |
| GEDCOM 5.5 import (people, events, families, sources) | ✅ Complete | 4 integration tests |
| GEDCOM import deduplication (fingerprint-based skip for existing people) | ✅ Complete | tested |
| JSON export and import (full round-trip) | ✅ Complete | — |
| TOML configuration file with XDG-compliant paths | ✅ Complete | 2 unit tests |
| CLI: person add/list/show/update/add-name/delete | ✅ Complete | — |
| CLI: event add/list/show/update/delete with all date qualifiers | ✅ Complete | — |
| CLI: relationship add/show/list/update/delete | ✅ Complete | — |
| CLI: place add/list/show/update/delete with parent hierarchy | ✅ Complete | — |
| CLI: source add/list/show/update/delete | ✅ Complete | — |
| CLI: citation add/list/update/delete | ✅ Complete | — |
| CLI: report stats/people/individual/ancestors/descendants/tree | ✅ Complete | — |
| CLI: search people (by name, sex filter) | ✅ Complete | — |
| CLI: search sources (by title, year range) | ✅ Complete | — |
| CLI: export gedcom/json/csv/events-csv/sources-csv/html/geojson/markdown | ✅ Complete | — |
| CLI: import gedcom/json | ✅ Complete | — |
| CLI: config (show active paths and settings) | ✅ Complete | — |
| ASCII family tree visualization | ✅ Complete | — |
| ASCII ancestor tree visualization | ✅ Complete | — |
| Ancestor report with Ahnentafel numbering | ✅ Complete | — |
| Descendant report with birth years | ✅ Complete | — |
| People list showing birth year | ✅ Complete | — |
| Individual report with life dates summary | ✅ Complete | — |
| Family group sheet report | ✅ Complete | — |
| Chronological timeline report | ✅ Complete | — |
| Narrative prose biography report | ✅ Complete | tested |
| Sources report (with citation counts) | ✅ Complete | tested |
| Place parent hierarchy (town → county → state) | ✅ Complete | 2 tests |
| Relationship notes editing | ✅ Complete | 1 test |
| Query system (PersonQuery, EventQuery, SourceQuery) | ✅ Complete | — |
| Extended relationship types (adoptive, godparent, half-sibling, step, foster) | ✅ Complete | tested |
| Media attachments (photos, documents, audio, video; link to people/events/sources) | ✅ Complete | tested |
| FTS5 full-text search across all entities | ✅ Complete | 4 tests |
| Relationship path finding (BFS; `person path --from X --to Y`) | ✅ Complete | 4 tests |
| Self-contained single-file HTML export | ✅ Complete | tested |
| Duplicate person detection (`kinforge check`) | ✅ Complete | tested |
| Research task tracking (`kinforge task`) | ✅ Complete | 8 tests |
| Upcoming reminders (`kinforge reminders`) | ✅ Complete | — |
| GeoJSON place export (`kinforge export geojson`) | ✅ Complete | — |
| Enhanced statistics (`kinforge report stats --detailed`) | ✅ Complete | — |
| Interactive TUI browser (`kinforge tui`) | ✅ Complete | — |
| TUI: add-event popup from detail panel (`a` key) | ✅ Complete | — |
| TUI: source delete with confirm popup (`x` key in Sources tab) | ✅ Complete | — |
| TUI Stats: top-5 places by event count | ✅ Complete | — |
| `kinforge export markdown` — Markdown family register | ✅ Complete | — |
| `kinforge report places` — places sorted by event count | ✅ Complete | — |
| `individual_report` shows linked Research Tasks | ✅ Complete | tested |
| Plugin API with event hooks (`PluginEvent`, `on_event`, `notify`, `unregister_all`) | ✅ Complete | 2 tests |
| TUI: cite event popup (`C` key, source search + page, adds citation to selected event) | ✅ Complete | tested |
| `kinforge report completeness` — per-person completeness score with colour bar | ✅ Complete | 2 tests |
| TUI: `?` help popup — context-sensitive keybinding reference for all tabs | ✅ Complete | — |
| TUI: `N` in Tasks tab — edit task notes via popup | ✅ Complete | 2 tests |
| `kinforge report anniversary [--days N]` — upcoming birth/marriage anniversaries | ✅ Complete | 3 tests |
| Sync crate skeleton | ✅ Skeleton present | — |
| Plugin API (built-in plugins, `ConsoleLogPlugin`, `EventCounterPlugin`) | ✅ Complete | 2 tests |
| Desktop GUI (`kinforge-desktop`, egui/eframe) | ✅ Complete | — |
| Cloud/file sync (`kinforge sync push/pull/status`) | ✅ Complete | 5 tests |

**Total: 122 tests passing, 0 failures, 0 warnings**

---

## Single-User Readiness Checklist

For one person to use Kinforge productively right now:

- [x] Build the binary (`cargo build --release`)
- [x] First run auto-creates the database directory and SQLite file
- [x] Configurable startup backups; independently verify backup and recovery before production use.
- [x] Add people, events, relationships, places, sources, citations via CLI
- [x] Use flexible genealogical dates: exact, approximate, before, after, or between
- [x] Link places in a hierarchy (e.g. town → county → state)
- [x] Attach media (photos, documents) to people, events, or sources
- [x] Run reports on individuals, ancestors (with Ahnentafel numbers), descendants, narrative biography
- [x] Track research tasks with priorities, statuses, and person links
- [x] Browse your data interactively with `kinforge tui` (or `kinforge-desktop` for the native GUI)
- [x] Sync data between devices via a shared directory (`kinforge sync push/pull/status`)
- [x] Search your database by name, notes, or full-text across all entities
- [x] Find the relationship path between any two people
- [x] Export your data to GEDCOM (importable into Ancestry, FamilySearch, etc.)
- [x] Export a self-contained HTML document for sharing
- [x] Export a GeoJSON file for mapping places with coordinates
- [x] Import a GEDCOM from another program to seed your database (duplicates are skipped)
- [x] See upcoming birthdays and anniversaries with `kinforge reminders`
- [x] Run data integrity checks with `kinforge check`
- [x] Override the database path via `--db` flag or `KINFORGE_DB` environment variable
- [x] Configure backup limits via `~/.config/kinforge/config.toml`

**Historical checklist only.** Production data entry requires release-specific acceptance of the mandatory gates in [AGENTS.md](AGENTS.md).

---

## How to Build and Install

### Prerequisites

- Rust toolchain 1.75 or newer (install via https://rustup.rs)
- No system dependencies — SQLite is bundled via the `rusqlite` "bundled" feature

### Build a release binary

```bash
git clone <repo-url>
cd KinforgeFamilyHistory
cargo build --release
```

The binary is at `target/release/kinforge` (Linux/macOS) or `target\release\kinforge.exe` (Windows).

### Optional: install to your PATH

```bash
cargo install --path kinforge_cli
```

Or copy the binary manually:

```bash
# Linux/macOS
cp target/release/kinforge ~/.local/bin/

# Windows (PowerShell)
Copy-Item target\release\kinforge.exe $env:USERPROFILE\bin\
```

### Run without installing

```bash
./target/release/kinforge --help
# or during development:
cargo run --bin kinforge -- --help
```

---

## How to Run Kinforge

On first run, Kinforge automatically:
1. Creates `~/.local/share/kinforge/` (Linux/macOS) or `%APPDATA%\kinforge\` (Windows)
2. Creates `kinforge.db` inside that directory
3. Applies the database schema
4. Creates a timestamped backup (if the database already exists and `backup_on_open = true`)

### Quick start example

```bash
# Add some people
kinforge person add --given "John" --surname "Smith" --sex male
kinforge person add --given "Mary" --surname "Jones" --sex female

# List everyone (IDs shown are UUIDs; prefix matching works for most commands)
kinforge person list

# Add a birth event (exact date)
kinforge event add --person <UUID-PREFIX> --event-type birth --date 1885-06-15 --place "Boston, MA"

# Add a source
kinforge source add --title "1900 US Census" --author "US Census Bureau" --year 1900

# Link event to source
kinforge citation add --source <SRC-PREFIX> --event <EVT-PREFIX> --page "sheet 12" --confidence primary

# Add a parent-child relationship
kinforge relationship add --person1 <PARENT-PREFIX> --rel-type parent-child --person2 <CHILD-PREFIX>

# Show a full individual report
kinforge report individual <UUID-PREFIX>

# Narrative biography
kinforge report narrative <UUID-PREFIX>

# Find how two people are related
kinforge person path --from <UUID1> --to <UUID2>

# Full-text search across all notes, names, sources
kinforge search fulltext "boston immigration"

# Research tasks
kinforge task add "Find baptism record for John Smith" --priority high --person <UUID-PREFIX>
kinforge task list
kinforge task done <TASK-PREFIX>

# Upcoming birthdays and anniversaries (next 30 days)
kinforge reminders
kinforge reminders --days 60

# Interactive TUI browser
kinforge tui

# See statistics (with histogram and top surnames)
kinforge report stats
kinforge report stats --detailed

# Export
kinforge export gedcom my_family.ged
kinforge export html family.html
kinforge export geojson places.geojson

# Import
kinforge import gedcom existing_family.ged

# Run integrity check
kinforge check

# Sync to a shared directory (push local data, pull remote changes)
kinforge sync push ~/Dropbox/kinforge-sync --device-id "my-laptop"
kinforge sync status ~/Dropbox/kinforge-sync
kinforge sync pull ~/Dropbox/kinforge-sync
```

---

## Backup System

Use the current [README backup instructions](README.md#desktop-backup-behavior) and [protected recovery instructions](README.md#protected-recovery-history).

- Store the live SQLite database on local disk. Use a separate destination for verified NAS backup copies, not a network share for the live database.
- Ordinary backups are verified SQLite-native snapshots; do not copy an open database file as a substitute, because committed data may reside in its WAL.
- Retention of ordinary backups does not prune protected recovery history.
- Keep independent original documents outside the application as well. Never place production data, archives or backup material in source control.

### Restoring from backup

Restore only to a new, nonexistent file outside the live database and backup trees:

```text
kinforge backup restore PATH_TO_VERIFIED_BACKUP NEW_DATABASE.db
```

For a protected `.kfr` recovery point, retain its adjacent `chunks` directory. Restore to a standalone new database using the same command. Verify restored people, relationships, sources, citations and original media before adopting the recovered file. Keep the previous live database and its recovery history intact. Never overwrite a live database with a raw file copy.

### Configuring backup behaviour

Use Settings → Edit backup settings in the current desktop application. Verify startup, periodic and close-time backup protection, ordinary retention and an independent backup destination. See the current README for configuration paths and defaults.

---

## Configuration Reference

Default config file location: `~/.config/kinforge/config.toml` (Linux/macOS) or `%APPDATA%\kinforge\config.toml` (Windows).

| Key | Default | Description |
|-----|---------|-------------|
| `database_path` | `~/.local/share/kinforge/kinforge.db` | Path to the SQLite database |
| `backup_on_open` | `true` | Create a timestamped backup every time the database is opened |
| `max_backups` | `10` | Maximum number of backup files to retain (oldest are pruned) |
| `log_level` | `"warn"` | Log verbosity: `"error"`, `"warn"`, `"info"`, `"debug"`, `"trace"` |
| `default_export_dir` | _(unset)_ | Default directory for exported files |

---

## Full CLI Command Reference

All commands accept `--db <PATH>` (or `KINFORGE_DB` env var) and `--config <PATH>` (or `KINFORGE_CONFIG` env var) as global flags. Most ID arguments accept a UUID prefix (first 8 characters suffice).

### `person`

```
kinforge person add --given <NAME> --surname <NAME> --sex <male|female|unknown> [--notes <TEXT>]
kinforge person list
kinforge person show <ID>
kinforge person update <ID> [--sex <SEX>] [--notes <TEXT>]
kinforge person add-name <ID> [--given <NAME>] [--surname <NAME>] [--name-type <birth|married|aka|other>]
kinforge person delete <ID>
kinforge person add-adoptive-parent --child <ID> --parent <ID>
kinforge person add-godparent --godchild <ID> --godparent <ID>
kinforge person path --from <ID> --to <ID>
```

### `event`

```
kinforge event add --person <ID> --event-type <TYPE> [--date <DATE>] [--qualifier <QUAL>] [--date2 <DATE>] [--place <NAME>] [--notes <TEXT>]
kinforge event list <PERSON-ID>
kinforge event show <ID>
kinforge event update <ID> [--date <DATE>] [--qualifier <QUAL>] [--date2 <DATE>] [--notes <TEXT>]
kinforge event delete <ID>
```

**Date formats:** `YYYY-MM-DD`, `YYYY-MM` (1st of month), `YYYY` (Jan 1)

**Qualifiers:** `exact` (default) · `approximate`/`abt` · `before`/`bef` · `after`/`aft` · `between`/`bet` (requires `--date2`)

**Event types:** `birth` · `death` · `marriage` · `divorce` · `burial` · `baptism` · `residence` · `occupation` · `education` · `military` · `naturalization` · `census` · `emigration` · `immigration` · any custom string

### `relationship`

```
kinforge relationship add --person1 <ID> --rel-type <TYPE> --person2 <ID> [--notes <TEXT>]
kinforge relationship show <ID>
kinforge relationship list <PERSON-ID>
kinforge relationship update <ID> [--notes <TEXT>]
kinforge relationship delete <ID>
```

**Relationship types:** `parent-child` · `spouse` · `sibling` · `adoptive-parent` · `godparent` · `half-sibling` · `step-parent` · `foster`

For `parent-child`/`adoptive-parent`/`step-parent`/`foster`: `--person1` is the **parent** role, `--person2` is the **child** role.

### `place`

```
kinforge place add --name <NAME> [--lat <DECIMAL>] [--lon <DECIMAL>] [--parent <ID>]
kinforge place list
kinforge place show <ID>
kinforge place update <ID> [--name <NAME>] [--lat <DECIMAL>] [--lon <DECIMAL>] [--parent <ID>]
kinforge place delete <ID>
```

### `source`

```
kinforge source add --title <TITLE> [--author <NAME>] [--publication <TEXT>] [--year <YEAR>] [--notes <TEXT>]
kinforge source list
kinforge source show <ID>
kinforge source update <ID> [--title <T>] [--author <A>] [--year <Y>] [--notes <N>]
kinforge source delete <ID>
```

### `citation`

```
kinforge citation add --source <ID> --event <ID> [--page <TEXT>] --confidence <LEVEL> [--notes <TEXT>]
kinforge citation list --event <ID>
kinforge citation update <ID> [--page <TEXT>] [--confidence <LEVEL>] [--notes <TEXT>]
kinforge citation delete <ID>
```

**Confidence levels:** `unreliable` · `questionable` · `secondary` · `primary` · `direct`

### `media`

```
kinforge media add --title <TITLE> --type <photo|document|audio|video|other> [--path <FILE>] [--description <TEXT>]
kinforge media list
kinforge media show <ID>
kinforge media update <ID> [--title <T>] [--description <D>]
kinforge media delete <ID>
kinforge media attach <MEDIA-ID> --entity-type <person|event|source> --entity-id <ID>
kinforge media detach <LINK-ID>
kinforge media for-person <PERSON-ID>
kinforge media for-event <EVENT-ID>
```

### `task`

```
kinforge task add <DESCRIPTION> [--priority <low|medium|high>] [--person <ID>] [--notes <TEXT>]
kinforge task list [--status <pending|in-progress|done>] [--priority <low|medium|high>] [--person <ID>]
kinforge task show <ID>
kinforge task update <ID> [--description <D>] [--priority <P>] [--status <S>] [--notes <N>] [--person <ID>] [--clear-person]
kinforge task start <ID>
kinforge task done <ID>
kinforge task delete <ID>
```

### `report`

```
kinforge report stats [--detailed]
kinforge report people
kinforge report individual <ID>
kinforge report ancestors <ID> [--generations <N>]
kinforge report descendants <ID> [--generations <N>]
kinforge report tree <ID> [--depth <N>]
kinforge report ancestor-tree <ID> [--depth <N>]
kinforge report family <ID>
kinforge report timeline <ID>
kinforge report sources
kinforge report narrative <ID>
kinforge report places
kinforge report summary
kinforge report path --from <ID> --to <ID>
kinforge report global-timeline [--limit <N>]
kinforge report birthdays
kinforge report census
```

`--detailed` adds a birth-decade histogram and top-10 surname frequency table.

`report path` prints the shortest relationship path between two people (BFS) with the number of degrees of separation.

`report global-timeline` lists all events across all people in chronological order. Defaults to 200 events; use `--limit` to adjust.

`report birthdays` lists all people with a known birth month and day, sorted by month then day — useful as an annual birthday reference card.

`report census` shows all people likely alive at each US decennial census year (1790–1940), based on known birth and death dates.

### `search`

```
kinforge search people   [--name <FRAGMENT>] [--given <FRAGMENT>] [--surname <FRAGMENT>]
                         [--sex <male|female|unknown>]
                         [--birth-year-from <YEAR>] [--birth-year-to <YEAR>]
kinforge search sources  [--title <FRAGMENT>] [--author <FRAGMENT>]
                         [--from-year <YEAR>] [--to-year <YEAR>]
kinforge search events   [--place <FRAGMENT>] [--event-type <TYPE>]
                         [--person <ID>] [--from-year <YEAR>] [--to-year <YEAR>]
kinforge search notes    <QUERY>
kinforge search citations --source <TITLE_FRAGMENT>
kinforge search fulltext  <QUERY>
kinforge search tasks    [--query <KEYWORD>] [--status <STATUS>]
                         [--priority <PRIORITY>] [--person <ID>]
```

### `export`

```
kinforge export gedcom <OUTPUT>
kinforge export json <OUTPUT>
kinforge export csv <OUTPUT>
kinforge export events-csv <OUTPUT>
kinforge export sources-csv <OUTPUT>
kinforge export html <OUTPUT>
kinforge export geojson <OUTPUT>
```

### `import`

```
kinforge import gedcom <INPUT>
kinforge import json <INPUT>
```

Import is additive — existing records are not deleted. GEDCOM import skips people with the same name + birth year already in the database. Both GEDCOM and JSON imports print a summary of records added (people, events, sources, relationships, places).

### `reminders`

```
kinforge reminders [--days <N>]     # default: 30 days ahead
```

Shows upcoming birthdays (Birth events) and anniversaries (Marriage events).

### `backup`

```
kinforge backup list
kinforge backup create
```

`backup list` shows all backup files for the current database (newest first) with file name, size, and path.
`backup create` creates a verified SQLite-native snapshot and applies ordinary backup retention. Use `kinforge backup restore POINT NEW_DB` for a non-overwriting verified restore. See the current README for protected recovery and independent backup behavior.

Backups are stored in a `backups/` subdirectory next to the database file, named `<stem>_<timestamp>.db`.

### `sync`

```
kinforge sync push <DIR> [--device-id <ID>]
kinforge sync pull <DIR>
kinforge sync status <DIR>
```

Sync data between machines (or between locations on the same machine) via a shared directory — a USB drive, Dropbox folder, network share, or any folder you can write to from multiple devices.

**How it works (additive-only merge):**

- `push` exports a full JSON snapshot of your database to `<DIR>/kinforge_export.json` and writes metadata to `<DIR>/kinforge_manifest.json`.
- `pull` reads the snapshot from the directory and inserts any records whose UUID does not already exist locally. **Existing records are never overwritten or deleted.**
- `status` compares your local database counts against the manifest without modifying anything.

**Workflow example (two machines sharing a Dropbox folder):**

```bash
# Machine A — push your data
kinforge sync push ~/Dropbox/kinforge-sync --device-id "macbook-alice"

# Machine B — pull Alice's changes
kinforge sync pull ~/Dropbox/kinforge-sync

# Machine B — check what has changed before pulling
kinforge sync status ~/Dropbox/kinforge-sync
```

**Notes:**
- The sync is safe to run repeatedly — already-present records are counted as `duplicates_skipped`.
- `--device-id` is a stable label for the machine that pushed; it appears in `status` output so you know which device last wrote to the directory. Defaults to `"local"`.
- For bidirectional sync, both machines should push and pull. Because the merge is additive, changes from both sides accumulate safely.

### `check`

```
kinforge check
```

Reports duplicate people (same name), orphaned citations, and other integrity issues.

### `config`

```
kinforge config show
kinforge config init
kinforge config set <KEY> <VALUE>
```

### `tui`

```
kinforge tui
```

Opens an interactive terminal UI with four tabs:

| Tab | Content |
|-----|---------|
| **People** | Scrollable list with birth years; `/` to filter by name; `Enter` for detail panel showing events and relationships |
| **Tasks** | Scrollable list grouped by status (In Progress → Pending → Done); shows priority badge and strikethrough for done tasks; `f` cycles status filter |
| **Sources** | Scrollable list with citation counts; `/` to filter by title; `Enter` for citation detail panel showing linked events |
| **Stats** | Database record counts and database file path |

**Key bindings:**

| Key | Context | Effect |
|-----|---------|--------|
| `Tab` / `Shift-Tab` | Any | Switch tabs |
| `↑` / `↓` or `k` / `j` | Any | Navigate list or scroll detail panel |
| `n` | People | Open inline popup to create a new person |
| `/` | People | Enter search/filter mode |
| `Esc` | Search / detail panel | Cancel search or close detail panel |
| `Enter` | People, Sources | Open detail panel; close if already open |
| `d` / `c` | Tasks | Mark selected task as Done |
| `n` | Tasks | Open inline input to create a new task |
| `n` | Sources | Open inline popup to create a new source (Title + Author) |
| `p` | Tasks | Cycle selected task's priority (Low → Medium → High → Low) |
| `x` | Tasks | Delete selected task |
| `e` | People | Edit primary name of selected person (prefilled popup) |
| `e` | Tasks | Edit selected task description and priority (prefilled popup) |
| `f` | Tasks | Cycle status filter (All → Pending → In Progress → Done → All) |
| `a` | People (detail open) | Open add-event popup (type ←/→, date, place) |
| `r` | People (detail open) | Open add-relationship popup (type ←/→, person name search) |
| `N` | People | Open notes editor popup (prefilled with existing notes) |
| `E` | People (detail open) | Edit the currently selected event (type ←/→, date, place) |
| `x` | People (detail open) | Delete the currently selected event (confirm popup) |
| `Enter` | Tasks | Open task detail panel (status, priority, notes, created date) |
| `x` | People | Open confirm-delete popup for selected person |
| `e` | Sources | Edit selected source (title, author, year; prefilled popup) |
| `/` | Sources | Enter search/filter mode for source titles |
| `x` | Sources | Open confirm-delete popup for selected source |
| `s` | People | Toggle sort order (name ↔ birth year) |
| `g` | People, Tasks, Sources | Jump to top of list |
| `G` | People, Tasks, Sources | Jump to bottom of list |
| `PageUp` / `PageDown` | People, Tasks, Sources | Scroll 10 items at a time |
| `q` or `Ctrl+C` | Any | Quit |

---

## Data Safety and Migration Policy

Production readiness is release-specific. Before upgrading or importing real data, verify the release's qualification manifest, make an independent SQLite-native backup, and test restoration to a new database. Preserve the old executable, database and original files until the upgraded copy is verified.

Kinforge uses SQLite WAL mode. Raw copies of an open database are not a reliable backup method. Do not overwrite the live database during recovery.

JSON archives are supplementary interchange/archival formats and have supported size limits. GEDCOM is not a complete backup. Keep verified native SQLite snapshots as the primary recovery format.

The current [README](README.md) and [SPDE rules](AGENTS.md) supersede historical claims about migration, backups, synchronization and version numbers.

---

## Architecture Overview

```
kinforge_core          — domain models, types, error type, validation
kinforge_storage       — SQLite persistence (rusqlite), schema migrations (v1–v4), FTS5
kinforge_config        — TOML config file, XDG path resolution
kinforge_query         — fluent query builders (PersonQuery, EventQuery, SourceQuery)
kinforge_import_export — GEDCOM 5.5 parser/writer, JSON import/export
kinforge_reports       — text report generators (individual, ancestors, narrative, HTML)
kinforge_viz           — ASCII tree renderers (family tree, ancestor tree)
kinforge_app           — Application facade: CRUD, search, tasks, path-finding, integrity
kinforge_cli           — clap CLI (binary) + ratatui TUI
kinforge_plugin_api    — plugin trait + built-in plugins (ConsoleLogPlugin, EventCounterPlugin)
kinforge_sync          — file-based sync (push/pull/status with additive merge, manifest)
kinforge_ui_desktop    — desktop GUI (egui/eframe: people list, detail panels, stats sidebar)
```

### Schema versions

| Version | Tables added |
|---------|-------------|
| 1 | `people`, `person_names`, `places`, `events`, `relationships`, `sources`, `citations` |
| 2 | `media`, `media_links` |
| 3 | `fts_index` (FTS5 virtual table) |
| 4 | `research_tasks` |

---

## What Is Not Yet Implemented

| Feature | Notes |
|---------|-------|
| Dynamic plugin loading from .so/.dll | Plugin trait and built-in plugins complete; runtime dylib loading not yet implemented |
| Network/cloud sync backend | File-system sync complete; network (SSH/S3/WebDAV) backends are extension points via `SyncBackend` trait |

---

## Roadmap

**Completed (recent):**
- [x] `kinforge person update-name` / `delete-name` — edit name entries in place
- [x] `kinforge_app::db` fully private — all access via `Application::database()` accessor
- [x] TUI: Sources tab with citation detail panel
- [x] TUI: task quick-complete (`d`/`c`), new task (`n`), priority cycle (`p`), delete (`x`)

**Near-term (v1.0.0 — complete):**
- [x] JSON import statistics (people, events, sources, relationships, places counts)
- [x] TUI: inline person creation (People tab, `n` key, two-field popup)
- [x] `kinforge backup list/create` — manual backup management CLI
- [x] TUI Stats tab: research task breakdown with progress bar
- [x] `BackupInfo` API + `Application::backup_now()` / `list_backups()`

**v1.1.0:**
- [x] TUI: `g`/`G` jump to top/bottom in all list tabs
- [x] TUI: `PageUp`/`PageDown` scroll 10 items at a time
- [x] TUI: `n` in Sources tab creates a new source (title + author popup)
- [x] `kinforge export events-csv` — all events as CSV (person, type, date, place)

**v1.2.0:**
- [x] TUI: `x` in People tab — confirm-delete popup (red border, y/any-key)
- [x] TUI: `s` in People tab — toggle sort order (name ↔ birth year); badge in list title
- [x] `kinforge person list --sort name|birth-year` — sorted person list

**v1.3.0:**
- [x] TUI: `e` in People tab — edit primary name (prefilled popup, works from list and detail panel)
- [x] TUI: person detail panel shows Notes section and media attachment count
- [x] `kinforge export sources-csv` — all sources as CSV (id, title, author, year, citation_count)

**v1.4.0 (Phase 17–18):**
- [x] TUI: `a` in person detail panel — add-event popup (14 types via ←/→, date, place)
- [x] `kinforge person show` — linked Research Tasks section
- [x] TUI: `x` in Sources tab — confirm-delete popup for sources
- [x] TUI Stats: Top Places section (top 5 places by event count)
- [x] `kinforge export markdown` — self-contained Markdown family register
- [x] `kinforge report places` — all places sorted by event count with coordinates

**v1.5.0 (Phase 19):**
- [x] TUI: `e` in Tasks tab — edit task description and priority via prefilled popup
- [x] TUI: `f` in Tasks tab — cycle status filter (All/Pending/InProgress/Done); title badge + (visible/total) count
- [x] TUI: person detail panel shows place name alongside each event (parallel vec pattern)
- [x] `kinforge search people --birth-year-from/--birth-year-to` — filter people by birth year range

**v1.6.0 (Phase 20):**
- [x] TUI: `r` in person detail panel — add-relationship popup (6 types via ←/→, person name search)
- [x] TUI Stats: avg events/person and citation coverage % derived metrics
- [x] `kinforge report summary` — compact overview: counts, completeness, top surnames + event types
- [x] `kinforge search tasks` — search tasks by keyword, status, priority, linked person

**v1.7.0 (Phase 21):**
- [x] TUI: `e` in Sources tab — edit source popup (title, author, year; prefilled)
- [x] TUI: `/` in Sources tab — filter sources list by title (context-aware search mode)
- [x] `kinforge report path --from --to` — print shortest relationship path with degrees of separation
- [x] `kinforge report global-timeline [--limit N]` — chronological timeline of all events across all people

**v1.13.0 (Phase 27):**
- [x] Plugin system wired into `Application`: `register_plugin()`, `plugin_count()`, live event dispatch in `add_person`, `add_event`, `add_relationship`, `add_task`
- [x] Two built-in example plugins: `ConsoleLogPlugin` (logs all events to stderr) and `EventCounterPlugin` (tallies by type, reports on unload)
- [x] `kinforge plugin list` — CLI command listing built-in plugins with IDs and descriptions
- [x] Desktop GUI (`kinforge-desktop` binary) — functional egui/eframe app: people list with search, person detail (events + relationships collapsible), stats sidebar, menu bar, sex colour dots, status bar
- [x] Integration tests: 117 total (112 → 117)

**v1.12.0 (Phase 26):**
- [x] TUI: `?` key — context-sensitive keyboard shortcut help popup (different content per tab and panel state)
- [x] TUI: `N` in Tasks tab — edit task notes via single-line popup (works from list and task detail panel)
- [x] `kinforge report anniversary [--days N]` — upcoming birthdays and marriage anniversaries within N days (default 365), sorted by days-until, with years-since label
- [x] Integration tests: 112 total (107 → 112)

**v1.11.0 (Phase 25):**
- [x] TUI: `C` in person detail panel — cite selected event (source search popup with ↑/↓ cycling, optional page field)
- [x] TUI: status bar updated — People detail shows J/K/X/C keys; Tasks shows `s: start`
- [x] `kinforge report completeness` — per-person scoring (birth date, birth place, sex, death date, relationships, citations); sorted lowest first with colour bar
- [x] Integration tests: 107 total (102 → 107)

**v1.10.0 (Phase 24):**
- [x] TUI: `J`/`K` in person detail panel — move relationship cursor; selected relationship highlighted with `»`
- [x] TUI: `X` in person detail — delete selected relationship (confirm popup)
- [x] TUI: `s` in Tasks tab — start a Pending task (sets status to InProgress)
- [x] `kinforge report missing-data` — lists people with no birth date, unknown sex, or no events
- [x] `kinforge report surnames` — surname frequency table with birth-decade ranges
- [x] Integration tests: 102 total (97 → 102)

**v1.9.0 (Phase 23):**
- [x] TUI: `↑`/`↓` in person detail panel selects individual events; selected event highlighted
- [x] TUI: `E` in person detail — edit selected event (type, date, place; prefilled popup)
- [x] TUI: `x` in person detail — delete selected event (confirm popup)
- [x] TUI: person create popup now includes Sex field (3rd field, ←/→ cycles Unknown/Male/Female)
- [x] `kinforge report census` — US census snapshots 1790–1940 showing who was likely alive

**v1.8.0 (Phase 22):**
- [x] Plugin API: `PluginEvent` enum with lifecycle hooks (`on_event`); `PluginRegistry::notify()` dispatches to all plugins; `unregister_all()` calls `on_unload` on each
- [x] TUI: `N` in People tab — edit person notes via prefilled single-line popup (works from list and detail panel)
- [x] TUI: `Enter` in Tasks tab — toggle task detail panel (status, priority, full description, notes, created date)
- [x] `kinforge report birthdays` — annual birthday reference sorted by month/day

**v1.14.0 (Phase 28 — final planned phase):**
- [x] `kinforge sync push <dir> [--device-id ID]` — export full DB to JSON + write manifest
- [x] `kinforge sync pull <dir>` — additive import (existing UUIDs skipped, never overwritten)
- [x] `kinforge sync status <dir>` — compare local counts vs remote manifest; hints for push/pull
- [x] `SyncManifest` JSON (device_id, pushed_at, export_version, per-entity counts)
- [x] `FileSyncBackend` implementing `SyncBackend` trait (extension point for future network backends)
- [x] 5 integration tests for sync (push creates files, manifest round-trip, pull imports, additive no-dups, status remote counts)
- [x] Integration tests: 122 total (117 → 122)

**All planned phases complete. Kinforge Family History is feature-complete.**

### Comparative originals and proof research

In Evidence > Compare evidence, select two assertions and choose **Compare preserved originals**. Select one source-linked preserved file per pane; both previews are verified against the managed original checksum. Image zoom/rotation and PDF page navigation are independent. The bounded viewer supports PNG/JPEG and Windows PDF previews plus bounded UTF-8 text; other files and originals over 32 MiB require verified extraction. An unavailable original is not silently replaced with an external file. Closing the viewer does not edit claims or originals.

Expand **Correlation and proof workplan** for same-source-record overlap. The generated proof draft preserves exact recorded readings, citations, classifications, transcription and review rationale. It is explicitly not a genealogical conclusion or an independence determination. Copy it or create a person-linked research task; saving the task persists an editable snapshot. The task is not an automatically refreshed proof graph.

### Sourced historical vector overlays

Place a UTF-8 file named historical-overlays.tsv beside location-references.tsv in the configured library directory. Each non-comment row contains exactly five tab-separated fields:

    layer name<TAB>first year<TAB>last year<TAB>source citation/provenance<TAB>lon,lat lon,lat ...

Use WGS84 longitude/latitude decimal degrees, signed inclusive years, at least two coordinate pairs, and a meaningful archival citation including the map date and georeferencing methodology. Split geometry into separate rows as necessary; repeat the same provenance. Blank/comment rows are ignored. Limits are 1 MiB, 1,000 paths and 20,000 vertices. An invalid row rejects the entire load. Select Sourced historical overlays and a map year; only rows valid in that year are drawn in gold on the map or globe. Modern borders, historical geometry and event periods are separate controls. No historical geometry is shipped or inferred by this format. Raster georeferencing, source-package management and time-varying jurisdiction models remain separate work.

### Persistent research cases (archive 1.7, database schema 15)

From Evidence > Compare evidence choose **Create persistent research case**, or use **Research cases** to reopen saved work. A case belongs to a specific individual and question. Draft hypotheses have distinct supporting and opposing assertion links, an explicit open/supported/rejected status and reasoning. Source lineage is case-scoped: A derived from B is directional; independence is an explicit reviewed assessment, never inferred from counts. Duplicate pairs, cycles, missing links and independence contradicted by a recorded shared ancestor are rejected. Add additional source records to represent derivative chains. Each revision retains its own full source and assertion snapshots and the five separately editable proof sections. Save appends a revision with a required change reason; older revisions are read-only and can be copied as JSON. Refreshing evidence is explicit and does not alter historical revisions. Stale concurrent edits are rejected. Case-linked person deletion (including a merge that would delete that person) is blocked instead of silently losing the research. Existing task snapshots remain available; they are not automatically converted. JSON archives and additive sync preserve case histories; older binaries reject schema 15 and archive 1.7 rather than discarding cases. Use a verified pre-upgrade backup for rollback, not an old binary on the upgraded database. Research case data is not a certified proof or a family-tree mutation. Historical raster packages and independent owner acceptance are separate qualifications.

### Historical raster packages

The flat historical map supports offline PNG/JPEG raster layers in addition to dated vector geometry. Place a directory named historical-rasters beside location-references.tsv. Its UTF-8 manifest.tsv has one row per layer, nine tab-separated fields:

    name<TAB>first year<TAB>last year<TAB>source and registration provenance<TAB>filename.png<TAB>SHA256<TAB>top-left lon,lat<TAB>top-right lon,lat<TAB>bottom-left lon,lat

The three coordinates specify outer pixel-edge corners in WGS84 decimal degrees. The fourth corner is derived by affine registration. Reproject non-WGS84 GeoTIFFs and nonlinear/warped sheets with a verified GIS tool first; do not use catalog bounding boxes as image corners. Preserve the original, metadata, transform, resampling method and registration uncertainty independently of the display PNG. Limit 128 layers, 128 KiB manifest, 32 MiB per image and 4096 pixels per dimension. Path traversal, invalid geometry, duplicate names, missing provenance, unsupported formats and mismatched checksums are rejected. Only the selected layer is decoded. Reload explicitly to pick up package changes. The selected map year controls visibility; **Focus image and use its map year** centers the image and selects its first valid year. The map's event filter remains independent. The globe also supports sourced raster textures; see the historical globe section. No historical map imagery is invented or shipped in the application binary. A package is external to the genealogy archive and must be separately backed up.

### Historical globe and jurisdiction references

The same verified historical imagery can be displayed on the globe. A bounded geographic texture mesh projects the image onto the visible hemisphere; hidden triangles are omitted, and narrow horizon gaps may appear where a cell crosses the visible edge. Focus image and use its map year opens the flat map for detailed sheet inspection. The default geographic view is the illuminated native 3D globe, with bounded magnification and explicit Map selection. The world globe never switches to a flat surface simply because a historical image is selected. Geographic registration remains approximate, not survey-grade.

An optional UTF-8 historical-jurisdictions.tsv beside location-references.tsv holds seven tab-separated fields:

    exact place UUID<TAB>exact stored place name<TAB>first year<TAB>last year<TAB>jurisdiction category<TAB>historical jurisdiction name<TAB>source provenance

Rows have inclusive signed years and required provenance, maximum 10,000 rows and 2 MiB. Duplicate rows and invalid date ranges reject the entire file. The selected place's historical jurisdiction panel shows all matching intervals at the selected map year, including overlapping or conflicting names. Year-level transitions can display both old and new names; no specific date is inferred. Categories may describe civil, parish, judicial or other jurisdictions. Reference files are read-only and backed up separately; place UUID and name must both match, and recorded place hierarchy is never rewritten. A missing reference means unknown, not the modern jurisdiction. For exact-date or uncertain event-date resolution, use the saved jurisdiction evidence workflow below.

### Saved historical jurisdiction evidence (schema 16, archive 1.8)

In Geography select a place, expand Saved jurisdiction evidence, and add a sourced record with inclusive Gregorian ISO start and end dates, category, name and provenance. Prepare an alternative from an existing record to retain conflicting readings; saved entries are append-only. The external year-level TSV remains a separate reference, not automatically imported. Event-date candidates show full coverage of recorded bounds, partial/open-ended overlap, or unresolved/approximate dates. Approximate dates do not exclude any record because their actual bounds are not known. These are research candidates, not automatic legal or genealogical conclusions. No recorded event, place or parent hierarchy is changed. JSON archives and additive sync preserve all saved records. Deleting a referenced place is blocked. Use complete JSON archives and verified database backups, not GEDCOM alone, to preserve these records. Older binaries refuse the new schema or archive; rollback requires the verified pre-upgrade backup. No automatic production migration is performed by qualification.

### Event place identity

CLI event entry with a place name now reuses a single existing case-insensitive, trimmed-name match. Multiple matches are rejected instead of choosing a location arbitrarily. Use event add --place-id with an existing UUID or unique prefix to disambiguate. Explicit place creation and previously recorded historical place identities are unchanged; existing duplicates are not automatically merged. Place lookup/insertion and event creation are transactional.

### Textured Earth and deep geographic navigation

The native OpenGL globe uses an embedded NASA GSFC Blue Marble April 2004 global texture with lighting. The 65,536x globe magnification keeps the native spherical renderer. The flat map supports 1,000,000x magnification, double precision geographic center, and pointer-centered wheel zoom. The displayed span is approximate at the center latitude. Global imagery cannot resolve streets; use regional or archival map packages for detail.
Optional modern-rasters/manifest.tsv beside location-references.tsv uses the same checksum-verified WGS84 registration format as historical-rasters. Modern references are explicitly separate from historical year filtering; use -9999 and 9999 for placeholder interval fields. They are drawn below historical sheets. The first available modern image is initially selected; up to two verified enclosing overview sheets are automatically drawn underneath it, and the user can select another or disable it. The modern raster panel offers focus, opacity and provenance. Source footprints, pixel resolution and actual acquisition dates govern usefulness, not camera magnification. No automatic network tile requests or inference of family addresses.
Opt-in developer-only native-qa feature captures 17 complete app views including deep map cameras using a private JSON archive imported into memory. Normal production builds omit this entry point.

### Visual release: 3D-first navigation

The family workspace defaults to native 3D and retains the explicit 2D chart and pedigree choices. Native tree camera supports 12x magnification. Controls have improved contrast; person labels have larger padding and depth shadows. Settings scrolls vertically, wraps long paths, and provides a compact backup-folder action with path tooltip. The world and detailed maps retain separate camera controls. Regional aerial imagery coverage is explicitly modern and limited to installed, verified packages.

3D family cards display recorded birth and death details (including conflicting-date indicators) when space allows. Compact name cards remain available when the larger card would collide with a node or another card. Hover exposes full recorded vital details and relationship information. Detailed camera sliders are collapsible, and Fit tree is directly accessible.

Visual workspaces offer Immersive view, which hides navigation and the family inspector. Exit immersive view or Escape restores navigation (Escape does not interrupt text input). Front, Oblique, Fit tree and Reset camera use a 360 ms eased camera transition; orbit, tilt, zoom and direct manipulation cancel an active transition.

Geographic studio: the globe and flat map fill the available canvas by default. Layers & filters opens a movable scrollable window for period, person, reference, and historical layer controls. Locations & evidence opens a separate movable scrollable window; selecting a new location opens its evidence automatically. Chronological links remain evidence references, not inferred journeys. Closing panels does not clear active filters.

3D identity medallions show initials or a preserved PNG/JPEG photograph explicitly linked to the person and classified as Photo. The checksum-verified original is untouched; the thumbnail fits the full image. No document scan or unrelated photograph is substituted. The per-scene cache is bounded to 64 people, loads one person per frame, and clears on leaving the family workspace or opening a different library. Linked photographs are not asserted to be individual portraits. Hover identifies the linked photo; if none is displayed, initials are used.

Family studio: relationship path, print/export, relationship legend and detailed 3D camera tools are movable windows, leaving the family canvas unobstructed by default. The chosen relationship path remains highlighted when its window closes. Tool windows are constrained below the toolbar to keep their toggle controls accessible.

The 3D immediate-family Adaptive layout option packs sibling groups larger than five into two spatial rows when canvas dimensions are at least 900 x 450 logical pixels. Both rows represent the same recorded generation. Compact windows retain classic rows; uncheck Adaptive layout to use classic rows at every size. Scene styling includes radial shading, larger nodes in spacious views, and stronger differentiated spouse and highlighted-path links.

Globe Reset, Center selected, Local detail, profile location focus and modern aerial focus use eased camera flights. Distant transfers pull back before rotation and approach the target with logarithmic zoom. Wrapped longitude avoids unnecessary full revolutions. Drag, wheel, zoom slider or Stop flight cancel animation. Camera flights do not represent historical journeys.

Globe location-specific camera actions are disabled unless a mapped location is selected. The visible-location and imagery provenance caption uses a high-contrast backing and wraps within the canvas.

Document research inspector: optional linked-research pane, page-fit and width-fit modes, manual magnification from 5% to 800% of the decoded preview image, rotation-aware fitting, centered smaller pages, visible display scale and collapsible verified-original metadata. Image display changes do not edit the original or its evidence links. Fit width may require vertical scrolling; maximum zoom enlarges decoded pixels rather than adding scan detail.

Original comparison supports side-by-side and either full-width pane, independently persistent rotation and fit-page/fit-width/manual magnification, collapsible original metadata, and centered previews. Image decoder supports up to 8192 pixels per axis and 64 Mi pixels, with a 256 MiB decoder allocation limit and bounded 4096-pixel preview. Larger images require verified extraction. Original bytes remain unchanged; displayed previews are not full-resolution originals.

Original-pixel detail is available from PNG/JPEG document inspection and comparison. It decodes the verified original within the existing dimension and allocation limits, then displays an unresampled region of up to 1024 x 1024 pixels. The reduced page navigator selects the region by click or drag; exact source X/Y coordinates, rotation and display zoom are independent controls. One shared detail window retains a decoded scan and region texture, released on close. Display zoom is in logical UI coordinates; physical screen scale depends on DPI. This is region navigation, not a continuous full-page tiled renderer. Original files and assertions are not modified.

Desktop shared design: original vector navigation symbols, visible selected/focused states, accessible widget labels, scrollable navigation, refined window surfaces and research metric cards. Source search matches whitespace-separated terms across title, repository, author, publication, notes and recorded year; technical source record IDs remain available in expandable details with copy control. Source metadata presentation is separate from transcription and citations.

Profiles show grouped recorded relatives at all widths, with direct navigation and no inferred relationships. Research overview displays separate evidence review and task queue cards, with a two-column layout above 850 logical pixels of available workspace and a stacked layout below it. Duplicate review uses names instead of technical IDs in visible labels.

Individual profiles have a persistent section toolbar for Overview, Evidence, Family, Timeline and Manage. Section jumps use immediate scroll positioning; selecting a different person through the people list or family overview returns to that profile overview. Life-event cards wrap text and actions, retain exact recorded dates and participants, provide direct location navigation, expandable notes and edit/media/citation actions. Family overview uses the main profile scroll rather than a competing nested scroll.


### Workspace navigation and backup visibility (2026-12-08)
Ctrl+Page Up and Ctrl+Page Down cycle the same twelve workspaces shown in the navigation rail. Navigation is suppressed during text input, active editing or confirmation workflows, including media, bulk-review and proof editors. Switching workspaces exits immersive mode. During backup/restore and protected shutdown, elapsed duration is displayed from a monotonic clock; it is not a completion estimate and does not bypass verification.


### Relationship-aware family space and profile cards (2026-12-08)
Spatial person labels display the exact direct recorded role relative to the focal person when layout permits; competing direct link types show "Multiple recorded links". The native GPU path and projected fallback use matching solid/segmented relationship styles with a revised legend. Additional diagonal placement candidates preserve readable nonoverlapping cards, with compact fallback for tight scenes. Profile vital records distinguish labels, original date strings, locations and missing values; record counts are visually separated. The overlay text remains screen-aligned; the existing depth-tested nodes and ray picking remain intact.


### Solid spatial person plaques (2026-12-08)
The native family scene now renders camera-facing, chamfered, extruded portrait and name plaques with front, back and side faces in the same depth-tested GPU mesh as relationship tubes. The convex-plane intersection used for selection matches the plaque geometry. Nameplates are positioned in a safe foreground depth layer to prevent tubes from obscuring names and roles; when there is insufficient projection headroom, nameplates retain the readable projected fallback. Names, roles and explicitly linked photo thumbnails remain screen-aligned for legibility. Plaques are not modeled human likenesses. Collision-aware labels and direct recorded roles are preserved.


### Desktop appearance (2026-12-08)
Settings > Appearance offers Dark and Light. The desktop preference is saved independently of the genealogy library and backup configuration, with a synchronized temporary file and replacement; invalid or unavailable preferences are reported, and the default is Dark. Custom navigation, profile, research summary tiles, person rows and evidence/backup warning colors adapt to the theme. Spatial, map and archival visualization canvases retain their specialist palettes.


### Literal recorded-name searching (2026-12-08)
The desktop people list, storage search and CLI PersonQuery share the RecordedNameSearch matcher. Whitespace separates literal substring terms; terms may occur in any order but must all occur within one recorded name variant. Prefixes and suffixes are included. Given/surname constraints must match that same variant. Unicode lowercase is used instead of SQLite ASCII LOWER; punctuation is literal, not a SQL wildcard. No transliteration, diacritic removal, Unicode canonical normalization, fuzzy identity assertion or automatic merging. Empty or whitespace-only searches include unnamed people. Storage scans name columns and hydrates matching people; the desktop list borrows matching rows and applies selection after rendering. Large-library search latency remains to be benchmarked.


### Large-library people loading (2026-12-08)
The complete people list is hydrated by one ordered LEFT JOIN, preserving unnamed people, all recorded variants, notes and row order. The desktop renders viewport-visible person rows rather than all matching rows; fixed-height labels truncate visually, with full names in hover text. Search still considers the complete library. The explicit synthetic benchmark compared identical 10,000-person, 20,000-name results: prior per-person hydration 77.44 ms, joined hydration 18.28 ms, selective literal search 15.65 ms. These are observed single-run in-memory Windows timings, not end-to-end production latency guarantees.


### Broad recorded-name search (2026-12-08)
Broad searches hydrate matching people with ordered joined queries in bounded 512-ID batches, without truncating results. A read savepoint keeps matching and hydration within one SQLite snapshot. Existing literal-name matching semantics remain unchanged. A synthetic on-disk benchmark of 25,000 people and 50,000 recorded names verified exact equality, with old per-person hydration alone 569.23 and 729.51 ms, complete broad searches including matching 277.07 and 521.96 ms, and selective searches 101.50 and 109.07 ms. These are observed warm/reopened-library timings, not guaranteed production latency; the old and new measured scopes differ.


### Transactional full-text index invalidation (2026-12-08)
Schema 17 tracks the dirty state of the derived full-text index. Authoritative inserts, updates and deletes in people, person_names, events, sources and places invalidate the index transactionally, including cascading deletion. A dirty search rebuilds and queries within one savepoint; an invalid search rolls back the refresh. Clean queries reuse the index without database writes within the search operation. An existing schema-16 index is marked dirty on upgrade. The existing FTS query syntax and relevance-ranked 100-fragment result limit are unchanged. The first search after an edit still rebuilds the full index; incremental per-record indexing and paged exhaustive results remain future improvements. Cross-connection invalidation and reopen were tested. Concurrent write races may return SQLite contention errors rather than silently serve stale results.


### Full-text result paging (2026-12-08)
The CLI search fulltext command now accepts --limit (1-1000, default 100) and --offset (zero-based, default 0). It reports the total matching text fragments and next-page options, or an explicit out-of-range message. The application/storage FtsPage API returns total, offset and results within one snapshot. Rank ties are ordered by rowid. Pages can change after intervening edits; this is not a frozen search session. Existing search_fulltext callers retain the 100-fragment convenience API. Page size is a memory boundary, not a total result cap.


### Research evidence discovery and larger immutable originals (2026-12-08)
The desktop evidence list and comparison studio match literal case-insensitive terms against the assertion field/value, assessment/classifications, source locator, transcription, translation, translation provenance, rationale, recorded person names and linked source metadata. Comparison retains competing readings even when only one matches. Search is discovery, not automatic proof. Schema 18 transactionally rebuilds the managed-originals table with the existing 128 MiB portable budget as its single-file bound, checks exact preservation of existing rows before replacing the table, and retains immutable insertion and media foreign keys. The 128 MiB total portable JSON original budget remains; large-library streaming interchange is still needed. Embedded PDF preview and comparison retain their independent 32 MiB processing safeguards; larger originals can be preserved and extracted, not claimed fully rendered. Earlier binaries cannot open schema 18; protected preimage restore is required for rollback.


### Family-tree scope and completeness (2026-12-08)
Immediate family includes direct recorded links plus children of recorded parents, other recorded parents of children, and children of a recorded partner. No synthetic parent or sibling edges are created. The shared graph feeds 2D and 3D views. Extended network defaults to all connected relatives, with optional distance filtering, and lineage depth can be selected through 32 generations. The explicit 300-individual display budget remains; this is not unlimited rendering. The chart reports visible people versus library total and link count; disconnected records are accessible through the focal picker. Focal-person search uses the same recorded-name matcher as the people list. Shared recorded parent groups do not establish biological or full-sibling status.


### Generation-aware tree and identity presentation (2026-12-09)
The extended chart arranges recorded parental and same-generation links by relative generation, reports inconsistent constraints, and separates relationships without generation semantics. These are display coordinates, not proof of ancestry. The spatial view separates immediate-family groups and packs extended generation bands in depth. The 2D chart measures name and detail text, uses theme-aware colors, loads explicitly linked photographs for visible cards from a bounded cache, and displays recorded claim/unresolved counts. The tree supports previous-focus navigation, literal recorded-name path selection, complete scoped 2D traversal with offscreen-card culling, and progressive spatial detail beyond the initial 300 people. Complete traversal is not yet a demonstrated unlimited-performance renderer. Compact controls and initial parent-row positioning reduce vertical clipping. Tree-only native QA captures seven views at each requested window size. Physical interaction, owner acceptance, large graph performance, dense spatial labels and branch-routing refinement remain open.


### Desktop foundation workflows (2026-12-09)
Settings offers persistent Compact (90%), Standard (100%) and Large (115%) interface zoom in addition to light/dark appearance. The independent desktop-scale preference is atomically saved before applying; invalid values report an error and fall back to Standard. Research includes Library text search: explicit FTS query, 25 fragments per page, total, previous/next, record titles, snippet and stable identifier. Search errors remain visible; changed query requires a fresh search before paging. The indexed entity classes are people, events, sources and places; event results open the associated person, place results open place details. This does not index all evidence assertions or document text. Library opening clears prior search results. Add Relationship filters all recorded name variants and uses a bounded visible list with short IDs and full ID hover, excluding the focal person. Existing transactional relationship validation remains unchanged.


### Preference recovery and exact-record navigation (2026-12-09)
Independent theme and size reset controls persist defaults even when the active value is already the default, repairing invalid saved preferences. Save failures do not apply the requested value or overwrite valid prior settings. Add Relationship requires a valid other person before Save is enabled; the selected record shows recorded vital dates, including multiple-date indications. Search matches recorded name variants; exact identity and direction are preserved even for same-name people. Library text search opens the exact matching event in its owning person's editor, and reports a blocked navigation when an event, source or place editor is already open rather than overwriting a draft. No relationship is inferred from matching names or dates.


### Reviewed relationship editing and removal (2026-12-09)
Both edit endpoints support recorded-name search, identity disambiguation and a virtualized picker, with the opposite endpoint excluded. Save requires two distinct existing people. Long evidence notes remain scrollable without obscuring the action buttons. Reviewed removal compares the expected record within the same reserved transaction as deletion, preserving newer changes and requiring the normal protected recovery point. Restoration is non-destructive to the original library.

### Complex-family chart and exact navigation (2026-12-09)
Generation and node boundaries retain recorded eligible parental links between visible individuals. The 2D chart centers on the selected card when focus or scope changes using explicit scroll offsets before painting; manual panning remains available. Library search preserves an open event, source or place editor and clears the old navigation error on successful retry.
### Complete native library exchange and retention
Use Import / Export > Complete native library to save the active file-backed library or restore a verified archive to a new local database. CLI: kinforge export native NEW.db; kinforge backup restore ARCHIVE.db NEW.db. Includes managed originals and library metadata, not external linked files. Native SQLite snapshots have no aggregate JSON size cap. JSON remains a bounded compatibility format. Retention skips redundant scans when no rotation is possible and verifies older independent snapshots via private local copies before allowing removal. No invalid snapshot is automatically removed. Local verification uses one temporary copy at a time.
### Person navigation history
People and Family Tree share one bounded session-local exact-person history. Back and Forward retain the active workspace, including immersive tree mode, clear the current name filters when navigating history, and never modify genealogical records. Opening another library resets history. New selections discard the forward branch; deleted records are excluded. History controls are disabled while forms and destructive confirmations are active.
### Add relative from a profile or tree
Select a recorded individual and choose Add relative. Select the explicit relationship role, fill in the new individual's details and optional relationship evidence notes, and save. The anchor remains the selected record at form opening, not a later selection or a name match. New person and relationship commit together. No spouse, additional parent, sibling or other inferred link is created. Cancel discards the draft. Existing individuals should be linked through Manage family relationships instead of creating a duplicate.
### Saved person groups (schema 19, candidate)

In People, choose a named collection or All people. Expand Manage groups to create a collection, add or remove the currently selected exact record, rename, or delete an empty collection. A collection named Bookmarks can be used as a personal bookmark list. Groups are organizational metadata, not assertions about family relationships. Membership is preserved in native snapshots and JSON v1.9.0; GEDCOM coverage explicitly reports omitted groups and memberships. Deleting or merging a grouped individual requires explicit membership removal first; this prevents silently losing collection membership. Dynamic saved searches and a dedicated bookmark shortcut remain separate requirements.


### Dedicated bookmarks

People now provides a dedicated Bookmarks filter and Bookmark selected / Remove bookmark action. The action applies to the exact selected person, including when that person is outside the current filter. Bookmark membership is stored as a reserved collection in schema 19 and created only when the first bookmark is added. An ordinary named group called Bookmarks remains separate. The dedicated collection cannot be renamed or deleted, and removing a bookmark uses the existing protected-write path. Native snapshots and JSON v1.9.0 preserve membership; a conflicting additive import requires review rather than overwriting or automatically combining different memberships. GEDCOM omission reporting includes the collection. No schema migration is necessary.


### Switch existing local libraries

Click the current library heading in the navigation sidebar to open the switch dialog. Enter the path of an existing current-schema local Kinforge database or select a previously visited library from this session's recent list. The active backup policy is retained. Required close/startup backup work must finish and its receipt must match the current change token before switching; editing is suspended during the barrier. A failed backup or target open leaves the current library and its selections intact. Canceling a switch does not terminate an already running backup.

The switch creates no database, performs no schema migration, and does not combine family trees. Use the protected startup opener for older supported libraries and explicit restore to a separate local file for backups. Successful switching clears all library-specific state, including people and source selections, reports, search filters, bookmarks, groups, and navigation history; appearance and session recent-library paths are retained. The recent list is session-only; the persisted startup configuration is not rewritten. Do not open a live database on network storage. Cross-library copying, concurrent multiwindow management, persistent recent libraries, and a guided new-library workflow are separate requirements.


The library selector also provides an optional "Remember recent libraries on this device" preference. By default only session history is retained. Enabling saves up to 16 recent absolute library paths in a separate local desktop preference, not in family records or the startup configuration. The startup screen lists saved libraries for explicit opening only; a missing, older-schema or invalid saved path cannot create, replace or migrate a file. Clearing recent history removes the saved path list, and disabling persistence writes an empty disabled preference. Neither operation deletes a genealogy library. This preference is not intended for concurrent multiwindow editing.


### Create a separate empty library

In the active library selector, enter a new .db filename in an existing local folder and choose Create new empty library. This is separate from opening an existing library. The current library's required backup must pass before the new file is published. Kinforge initializes and verifies an empty schema in memory, then uses its existing atomic, no-overwrite snapshot publication path. An existing destination, SQLite sidecar, or recognized backup filename is rejected. The previous library remains unchanged and can be reopened using the selector. If opening a successfully published empty library later fails, the new file is retained for review rather than automatically deleted. A native folder chooser and dedicated startup creation wizard remain separate requirements.

