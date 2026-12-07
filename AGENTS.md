# Kinforge production engineering rules

Priority: Safe Production Data Entry (SPDE), before optional features.
Use the owner-approved server-local build host and NAS for durable project
records and releases. No persistent development checkout, build artifacts,
toolchain or virtual environment on the owner workstation; no SMB builds.
No paid CI or new hardware. Coordinate with other projects.

Before work, inspect existing checkouts, worktrees, processes, git status,
remote refs and available storage. On Zen, the owner expressly overrides the
percentage-based capacity gate (2026-12-07). Use measured absolute headroom
and projected peak use; reuse the existing cache. For the current cached build
batch, require at least 35 GiB before compilation and 25 GiB before staging;
reassess measured requirements for future batches, do not treat these floors
as disk exhaustion or as a percentage requirement. Reuse one checkout and bounded shared caches. Initial
project budget: 15 GiB build output, 2 GiB temporary tests; NAS source
250 MB, temporary workspaces 1 GB, logs 250 MB, releases 1 GB.
Do not create duplicate build trees; stop before budget exhaustion.

Every batch: inspect, implement, test, verify, audit, correct, retest,
merge, deploy, verify deployment, freeze, clean, verify cleanup.
Retain only justified rollback artifacts and bounded reusable caches.
Reconcile all work before deleting identified project-owned temporary files.
Never delete production data, original documents, valid backups, unrelated
files or uncommitted work. Measure disk consumption before and after.
No fake test, merge, deployment or cleanup claims.

SPDE gates: reproducible locked builds; SQLite-native WAL-consistent backups
and verified restore; transactional imports/migrations/updates; recoverable
deletion; complete versioned archival round trips; accurate historical
dates, citation/reference preservation, reviewed duplicates, conflicting
assertions, provenance, transcriptions and managed documents; essential
desktop entry/edit/search/backup/restore workflows; safe upgrade/rollback;
native installation and runtime qualification. Separate production,
staging and development. Never test destructively on production data.
No private genealogy in public source control, logs or fixtures.
Disable unqualified optional functionality.

Report exact commit, changed files, commands, tests, audit, deployment,
frozen gates, cleanup, storage delta, blockers and next actionable priority.
Resume interrupted work rather than duplicating it. Do not mark a feature
complete until applicable qualification and cleanup gates pass.

## Product superiority requirement
Read and execute PRODUCT-STANDARD.md before planning any feature or UI work.
The owner requires academic-grade competitive superiority, not basic parity.
Maintain traceable competitor capabilities and end-to-end acceptance evidence.
Visual acceptance includes rendered review and native interaction; successful
compilation and tests alone are insufficient. SPDE and privacy remain mandatory.
