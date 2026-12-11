# Paid RootsMagic 12 minimum parity gate

Baseline reviewed 2026-12-09: https://help.rootsmagic.com/RM12/feature-list.html and https://www.rootsmagic.com/rootsmagic/essentials . Full paid edition, not Essentials. These are documentation comparisons, not a licensed hands-on comparison. No overall percentage or superiority claim is justified.

| Group | Kinforge evidence / status | Acceptance required before closure |
| --- | --- | --- |
| P01 Core files, data integrity, recovery | 046f036 native library exchange and SMB rotation qualified; independent production recovery verified; incomplete | Restore originals and all metadata; crash/recovery, independent retention, database maintenance; qualify native library exchange |
| P02 People and family navigation | Exact-ID shared People/Tree history and contextual atomic relative creation with 13 directed roles, evidence notes, tree/profile entry, cancellation and native captures; incomplete | Add relatives in context, manage multiple families, complete sortable people/couple/association workspaces, history/bookmarks, complex family and responsive native tests |
| P03 Data entry and family facts | Existing event and relationship editing, evidence claims; incomplete | Age display, shared roles, custom types, fact copy/move, private facts, multi-editor identity and draft handling |
| P04 Sources and citations | Existing source/citation/claim CRUD and original linkage; incomplete | Guided reusable source templates, citation reuse, source comparison, reviewed merge, bulk attribution and conversion, citation-level report proof |
| P05 Search, groups and problems | Full text pagination and exact navigation tested; incomplete | Advanced combinable filters, persistent groups and queries, interactive findings, reviewed correction and reversible bulk operations |
| P06 Places and addresses | Historical geography and map workspaces exist; incomplete | Place reverse hierarchy, edit from event list, normalization/geocoding, address and repository management; historical locality uncertainty |
| P07 Media and research workflows | Managed originals, document viewing, tasks and research cases exist; incomplete | All entity links, missing-file repair, collections, annotations, research log filters/print, large original acquisition and recovery |
| P08 Reports and publishing | Existing report crate and chart export; incomplete | Family summaries, flexible lists, kinship, citations/indices, narrative variants, custom formats, books, vector/PDF and office-format export, privacy |
| P09 Chart views | 2D/3D tree, pedigree, depth and focal regressions; incomplete | Ancestor/descendant fan and wall charts, bowtie/hourglass, selectable layouts, print tiling, text legibility, accessibility, native interaction and owner approval |
| P10 Collaboration and interchange | GEDCOM and native data, existing reviewed merge and sync; incomplete | Versioned GEDCOM round trips, supported vendor import fixtures, file comparison, reviewed copy across libraries, conflicting concurrent edits, multiwindow |
| P11 DNA and kinship | No qualified paid-equivalent DNA workflow demonstrated | Permissioned matches, relationship and shared-cM evidence, clustering, complex pedigrees, DNA reporting; distinguish estimates from evidence |
| P12 External research integration | Not qualified | Lawful authorized provider access, imports, source hints, bidirectional sync where licensed, preview and conflict resolution; no unauthorized scraping or invented availability |
| P13 Usability, portability and maintenance | Windows release installed, native captures; incomplete | Full keyboard access, responsive workflows, no clipped dialogs, crash safety, settings, accessibility, Windows performance, supported platform qualification |
| P14 Specialized genealogy utilities | Not fully audited | Date and phonetic utilities, family health/privacy if opted in, historical/religious fields and other documented full-edition functions |

Every row remains open until individual feature inventory, reproducible workflow tests, native interaction, data integrity, and release evidence demonstrate completion. External services require authorization; platform restrictions must be reported rather than relabeled as parity. Prioritize P01-P05 for daily family research, then P06-P10 and P11-P14 in parallel where safe. Update individual gate evidence on every completed release.


## 2026-12-10 independent source implementation — pending qualification

The development01 People-directory/existing-relative work remains in its existing checkout; it is not included in this branch. The following report batch is deliberately isolated from that work.

| Requirement | Implementation and acceptance scenario | Status |
| --- | --- | --- |
| P08-01 Correct conventional ancestor numbering | Lone maternal parent is slot 3, maternal grandfather slot 6; competing/unknown parents remain visible without false numbering; arbitrary-depth decimal numbering | Source committed; synthetic tests authored, not executed |
| P08-02 Safe biological lineage traversal | Distinct legitimate pedigree-collapse paths retained; malformed cycles terminate explicitly in both reports | Source committed; synthetic tests authored, not executed |
| P08-03 Multi-partner family group sheets | Only explicitly recorded shared biological children appear under partner groups; unassigned children and other typed roles remain separate | Source committed; synthetic tests authored, not executed |
| P08-04 Vital-event evidence preservation | Competing exact/approximate vital dates, explicit joint/adoption participants, source titles, citation locators, confidence, notes and record identifiers retained | Source committed; synthetic tests authored, not executed |
| P05-01 Relationship problem review | Duplicate links, competing biological parent slots, exact cyclic components and isolated individuals identified without modifying records | Source committed; synthetic tests authored, not executed |
| P05-02 Chronology problem review | Conflicting exact birth/death dates, death before birth and parent born after child; uncertain dates excluded from exact checks | Source committed; synthetic tests authored, not executed |
| P05-03 Review command and API | `kinforge report problems` provides exact person, event and relationship identifiers; structured API supports later desktop integration | Source committed; CLI/native qualification pending |

No requirement is closed by this entry. Required next gates: reconcile with development01 work, rustfmt, locked release-mode report and CLI tests, strict workspace Clippy, full regression suite, optimized build, native report interaction, deployment, production integrity and cleanup. No owner visual freeze or paid-parity claim. No private family data in source or fixtures.

### P02/P05 static person groups — source qualification 2026-12-10

Schema 19 introduces exact-ID person collections and membership, with transactional validation and protected removal. Native snapshot/restore/reopen, v18 migration, JSON v1.9.0 roundtrip and conflict rollback, explicit GEDCOM omissions, sync manifest counts and full-window group creation/membership tests are implemented. 417 regular optimized Linux tests (130 desktop), zero failures, five opt-in ignored; strict Clippy passed. Temporary fixture storage was RAM-backed after a physical-disk recovery test stalled and was stopped; physical durability and Windows migration/native acceptance remain open. No production schema upgrade or owner visual freeze. Dedicated bookmark shortcuts and smart groups remain open.


### P02 dedicated bookmarks — candidate source qualification 2026-12-10

Dedicated People bookmark toggle and filter use exact person IDs, existing schema-19 transactional collections, and a reserved collection identity. Separate ordinary groups, lazy creation, protected removal, empty-filter semantics, portable JSON roundtrip and conflict rejection verified by three new tests. Full optimized Linux workspace regression: 420 regular passed (131 desktop), 0 failed, 5 opt-in ignored, using isolated RAM-backed fixtures. Strict workspace Clippy passed. Native QA scope added; Windows build and native qualification pending. No schema upgrade or production data modification; no owner visual freeze or full paid parity claim.

### P02 dedicated bookmarks — native qualification 2026-12-10

Candidate aef9e11: optimized Windows production and QA builds passed. Native Windows local-SSD tests: 47 storage, 44 interchange, 132 desktop (223 regular tests; zero failures on supported short fixture paths). The initial storage run with a 125-character fixture root failed the existing standalone backup test with SQLite CannotOpen; the unchanged executable passed on a 47-character root. Long-path backup handling remains an open defect, not a qualified capability. Actual compact light (900x600 logical) and large dark (1440x900 logical) native captures completed and were inspected; two exact bookmarked people displayed, controls fit, selection preserved. Private captures and logs retained locally pending NAS access; transient test executables removed with canonical binaries retained on development01. SMB authentication failure blocks NAS staging and deployment; no credentials changed. Production remains 24eaec9 / schema 19. Owner visual freeze and full paid parity remain open.

### Windows long-path backup qualification correction — 2026-12-10

The failed standalone backup test used raw SQLite default-VFS connections to create a deliberately invalid snapshot. Production file-backed connections already use the Windows long-path VFS. Corrected the three raw test-only connection sites to use the production helper, retaining the negative assertions and expanding the explicit over-260-character test to reject a newer-schema snapshot without publishing a destination. Linux storage: 46 passed, three opt-in ignored; storage strict Clippy passed. Windows storage on the same 125-character fixture root that originally failed: 47 passed, zero failed, three opt-in ignored, including the expanded long-path test and standalone WAL/fast-copy test. No production storage logic changed. NAS staging and deployment remain pending SMB access; Linux physical-disk timing gate remains open.


### P02 protected in-session library switching — source qualification 2026-12-10

Current-schema existing-library switch uses a no-create/no-migration storage path, explicit file selection, session recent paths, active-editor and backup-worker guards, verified backup receipt/token barrier, and a fresh desktop session after successful target reads. Failed backup or invalid target preserves the current library. Two new isolated file-backed tests cover switching and returning between distinct same-name people and bookmarks, stale state clearing, draft and missing-path rejection, and failed backup/invalid target preservation. First full-window regression exposed a compact sidebar overflow; replaced the extra button with the existing clickable library heading and repeated full workspace qualification. 422 regular Linux tests (133 desktop), zero failures, five opt-in ignored, RAM-backed isolated fixtures; strict Clippy passed. No schema or production data change. NAS staging unavailable; Windows native migration-free switch, visual inspection, physical-disk timing, owner approval, persistent recent libraries, cross-library copying and concurrent multiwindow qualification remain open.


### P02 library-switch audit — 2026-12-10

Initial candidate 171c963 passed 134 native Windows desktop tests (zero failures, one opt-in ignored), including compact navigation and both switch/backup tests. Added validation of all required data tables, protective relationship/place/joint-event and FTS triggers, FTS state and foreign keys before enabling writes in the target. The adversarial storage test confirms refusal of missing archive table, missing cycle trigger, invalid index state and orphan records without changing the rejected database's bytes. The successful switch resets retained egui memory as well as application data to prevent old text-edit history carrying across libraries. A new compact full-window pointer test exercises invalid and valid destinations and verifies widget-state clearing. Final locked optimized Linux suite 424 passed, five opt-in ignored, zero failures; isolated RAM-backed fixtures; strict workspace Clippy passed. Added native library-switch capture scope. Windows qualification of the hardened revision, large-library switch latency, NAS staging, deployment and owner visual acceptance remain open. No production schema or data change.


### P02 persistent recent libraries and renderer isolation — 2026-12-10

Hardened revision f05a21c passed 48 Windows storage and 135 desktop tests, zero failures, and compact light/large dark native library-switch captures were inspected. Follow-up audit identified the native GL availability flag being reset along with private widget memory; retained only the non-library renderer flag and verified that old widget data remains cleared. Added opt-in local recent-library persistence with bounded validated preference format, atomic replacement, explicit clear/disable, and startup opening through the existing-current-only opener. Tests cover persisted list reload, duplicate paths, missing and invalid target refusal, unchanged config, explicit history controls, and GPU flag preservation. Initial startup regression failed due to missing fields in the isolated test TOML; fixture corrected, then all 426 regular Linux workspace tests passed, five opt-in ignored, strict Clippy passed. Final Windows history qualification and NAS staging remain open; no production data/schema changes. Persistent history is off by default, and no concurrent multiwindow support is claimed.


### P02 explicit in-session library creation — 2026-12-10

Revision 4ad1452 completed 137 Windows desktop tests, zero failures, and both recent-library native captures were inspected. New explicit Create new empty library action uses the existing verified no-overwrite snapshot mechanism and required backup barrier. Tests verify rejection of existing destination and sidecar, failed backup preventing publication, successful empty schema creation and returning to the unchanged source library. First focused test compile caught a test-only borrow conflict; corrected before qualification. All 428 regular Linux workspace tests passed, five opt-in ignored, strict Clippy passed. Windows build and native qualification of creation remain pending. NAS authentication continues to block staging; no production data or schema changes.


### P02 library creation - Windows regression requalification (2026-12-10)

Retained Windows desktop test executable for candidate 83aa0fc (SHA-256 7aa16f213087124c8f2dd2a9729243ba8759ae398332c15630077d8a0ce248d1) independently rerun with --test-threads=1 and a fresh isolated TEMP/TMP root. 139 passed, zero failed, one opt-in private visual test ignored, 6.47 seconds, exit 0. Fixture directory empty afterward and removed. Covers isolated no-overwrite creation, failed-backup refusal, protected switching, recent history and exact bookmarks. This is a rerun of a retained binary, not a fresh source build or physical visual acceptance. No production data, installation or schema touched; no NAS staging or deployment claim. Selected-person copy and native creation visual acceptance remain open. No freeze.

### P02 explicit clearing of damaged local library history (2026-12-10)

Corrected a privacy and recovery gap: a corrupt preference no longer prevents the explicit Clear recent library list action from replacing the damaged preference with a path-free disabled preference. The startup clear control remains reachable when loading fails and the list is empty. Session-only clearing does not create a preference; a failed replacement retains the error and restores the in-memory list. Added a full desktop regression source test covering these cases. Formatting and diff checks passed. WSL RAM-backed focused harness compiled the actual history module, actual core crate and extracted exact three desktop methods plus regression using a reduced non-UI host; two tests passed, zero failed. Temporary 170 MiB RAM harness removed and absence verified. Harness-only unused dependency warnings; no full desktop compilation, physical UI qualification, deployment or freeze claimed. Existing selective-copy work not modified.

### P02 exact-person identifier search (2026-12-10)

People directory accepts a complete UUID or explicit case-insensitive id: prefix, using typed PersonId equality rather than substring matching. Invalid explicit IDs return no rows; ordinary name search, sorting and active sex/name/group filters remain intact. Search placeholder advertises name or person ID. Focused RAM-backed Rust harness used the actual core crate and exact directory search/cache/sort code and tests, omitting only the GUI controls method/import. Three tests passed, zero failed; harness-only dead-code warnings for omitted GUI labels. Formatting and diff checks passed. Temporary 147 MiB RAM harness removed and absence verified. Native desktop build, full regression, visual acceptance and deployment remain outstanding. No production data modified.

### P02 explicit exact-person clipboard identifier (2026-12-10)

Profile overview now exposes Copy person ID, with full identifier in its tooltip. Clipboard output contains only the selected record UUID and is emitted only on explicit button click. Actual directory module and core crate tested against locked egui 0.34.3 in an isolated RAM harness using direct egui import instead of eframe reexport. Four tests passed including pointer press/release and output command checks for duplicate-name and unnamed records; no failures or skips. No system clipboard or native full-window verification claimed. Four harness-only dead-code warnings reflect unused filter controls. 285 MiB temporary RAM harness removed and absence verified. Full desktop build, integration, native visual acceptance and deployment remain open.

### P02 reveal selected person through conflicting filters (2026-12-10)

Added an explicit Find selected person action when a current record is outside the filtered People directory. The action sets an exact-ID search, clears sex/name and collection filters, preserves sort order and selection, and requests repaint. Added a full-window interaction regression (authored, not executed) covering combined group, query and directory filtering with same-name individuals. Focused directory module tests against locked egui 0.34.3: five passed, zero failed, no skips; reduced harness used direct egui import and emitted four unused-code warnings. Formatting and diff checks passed. 285 MiB temporary RAM build removed and absence verified. Full desktop compilation, full-window test, native visual qualification, deployment and freeze remain pending. No production data touched.

### P02 ordered filtered-person navigation and clear-all filters (2026-12-10)

Added Previous and Next controls and current result position to the People directory. Exact selected identity determines adjacent positions in the currently sorted and filtered result set; empty, hidden and boundary cases do not wrap or silently jump, and navigation is disabled during an open editor. Explicit navigation requests list scrolling. Added Clear all filters for search, name, sex and collection membership filters, preserving sort order and existing records/memberships. Focused directory module using locked egui 0.34.3 passed seven tests, zero failures or skips; four harness-only dead-code warnings. Full-window collection navigation and clearing interaction test authored but not executed. Formatting and diff checks passed. Temporary 285 MiB RAM harness removed and absence verified. Full desktop compilation, native scrolling and visual acceptance, release and freeze remain pending. No production data changed.
