# Resumable release staging (qualification candidate)

Based on 02c05eba6a7b10af38f3886970ac1497acdc5183. The staging helper and synthetic regression suite have been recovered and their Git blob identifiers independently matched to the tested copies. Linux Python 3.13.5: all 19 tests passed twice; Windows and actual authenticated SMB execution remain unqualified.

From the scripts directory, run `python -m unittest -v test_stage_release` using an existing approved Python 3.10+ runtime. This standard-library-only engineering helper is not a Kinforge runtime dependency. It never builds or installs binaries, authenticates to a share, reads a genealogy database, or overwrites a completed release. Run `python stage_release.py PACKAGE PRIVATE_STAGING_ROOT` only after native qualification. The source package must have exactly the six expected files and the version-2 qualification receipt must bind the full source commit, both executable SHA-256 digests, and the private evidence ZIP digest; every archived member must be covered by its internal SHA256SUMS.txt. The default 25 GiB source reserve and 1 GiB package bound remain in effect. Overall NAS retention and release-space budgets must be reconciled separately. Use only a trusted private staging root and cooperating writers.

A matching partial transfer resumes after checking its entire existing prefix. Mismatched files and inventories are preserved, never silently overwritten. Interrupted inventory creation may require manual reconciliation. Publication requires complete verification and a same-root rename. Real SMB lock, rename and durability behavior must be tested on the approved native host before use; no claim of crash-proof operation over SMB is made.

No private data, evidence archive, binary or credentials are present in this branch. Do not merge, deploy or freeze until the required native gates pass. The latest tested production candidate is 02c05eb; the last observed installed release remains 75730d9. The helper does not establish that either application release is fully qualified.

2026-12-08 Windows synthetic qualification: Python 3.14.3, 22 tests collected, 21 passed, one skipped (symbolic link creation not permitted), zero failures. Canonical path handling corrected in fixture; hard-linked files rejected; Windows junction rejection and independent-process lock contention tested. Initial assertions failed on short-path alias and the OS-specific PermissionError subtype; corrected and repeated. Real SMB execution remains unqualified; no deployment or production changes. Existing approved runtime only; no new dependencies installed.

2026-12-08 actual Windows/SMB synthetic qualification passed on the authorized private NAS staging root. Run python -B smb_qualification.py PRIVATE_STAGING_ROOT only against an approved private root. It generates a unique small synthetic package and isolated destination, tests independent-process SMB lock exclusion, verified matching partial resumption, file flush and same-root publication rename, idempotent re-verification and conflict refusal. Successful test cleans only its synthetic destination; failures preserve it for review. All checks passed, including cleanup. Synthetic tests use zero source reserve only because no production release is staged. No production installation or genealogy data touched. Physical NAS power-loss durability remains untested; do not claim crash-proof operation. The documented production staging reserve remains in force.

2026-12-10 evidence-path integrity correction: before writing any staging files, reject ambiguous or nonportable ZIP member paths, including empty components, trailing dots/spaces, Windows reserved device names and invalid characters, case-alias directories and file/directory conflicts in either order. Shared correctly spelled directory prefixes remain valid. Initial synthetic regression reproduced acceptance of ambiguous paths; corrected implementation passed 25 collected Windows Python 3.14.3 tests (24 passed, one skipped because symbolic link creation unavailable, zero failures), final run 2.176 seconds. This revision has not been retested on actual SMB. No production binaries built or deployed and no genealogy data touched.

### Version-2 qualification receipt

The first five lines of QUALIFICATION.txt must be:

```text
Kinforge-Qualification-Receipt: 2
Commit: FULL_40_CHARACTER_LOWERCASE_COMMIT
SHA256_DIGEST  kinforge.exe
SHA256_DIGEST  kinforge-desktop.exe
SHA256_DIGEST  private-qualification.zip
```

Use actual 64-character hexadecimal SHA-256 digests, with two spaces between each digest and filename. Optional narrative follows a blank line. LF and CRLF are accepted. The three checksum entries may appear in any order, but duplicates or extra entries are rejected. The qualification operator must record these values from the actual qualified artifacts; this is a consistency check, not a digital signature or proof that the claimed tests ran. Never generate a new qualification receipt merely to legitimize an unqualified package.

Legacy receipts are rejected, including previously staged or interrupted packages passed to the new helper. Existing packages are not rewritten, removed or automatically upgraded. Reconcile older packages with their original verified qualification evidence before attempting a new-format release; preserve existing inventory conflicts for review.

2026-12-10: two initial negative regressions reproduced acceptance of a changed executable and a different commit with an unchanged receipt. Updated synthetic fixtures and SMB harness to the new format; corrected an initial CRLF parsing failure. Final Windows synthetic results recorded below; actual SMB requalification remains open.

Final Windows Python 3.14.3 synthetic suite: 29 collected, 28 passed, one skipped (symbolic link creation unavailable), zero failures, 2.410 seconds. No actual NAS or production data touched.

Cross-platform requalification of 7679475: exact stage_release.py, test_stage_release.py and smb_qualification.py Git blobs verified in RAM-backed Linux (WSL) temporary directory. Python 3.12.3: 29 collected, 28 passed, one platform-specific skipped, zero failures; symbolic-link test passed. Two independent local synthetic transfer harness runs (Windows NTFS and Linux RAM filesystem) passed lock contention, partial-prefix resume, flush, publication rename, complete checksum verification, idempotent reopen, conflicting-package refusal and isolated cleanup. These were LOCAL filesystem tests, not NAS/SMB tests, despite the harness's generic output labels. No persistent checkout or build created. Git merge-tree for eecd3c0 and 7679475 succeeded without conflicts; main remains 30ccbf8. Actual approved SMB root not available for this run; no main merge, deployment or freeze.

2026-12-11 actual authenticated Windows SMB requalification on the approved private staging root: version-2 receipt harness passed independent-process lease, partial prefix resume, flush, same-root rename, checksum verification, idempotent reopen, conflicting release refusal and isolated cleanup. No existing release or production records modified.

### Aggregate staging budget

The staging helper now enforces a separate 1 GiB aggregate logical-byte budget
in addition to the per-package limit and the source free-space reserve.
All existing regular files, including legacy packages, inventories, incomplete
transfers and unrecognized files, count toward occupancy. Existing matching
partial bytes are not counted twice. The prospective remaining transfer and
new inventory must fit before any pending directory is created; occupancy is
checked again before publication. A verified existing release can be reopened
without adding package bytes even if the root exceeds the budget.

Cooperating publishers acquire the shared .staging-budget.stage-lock lease
before the per-release lease. Both remain on disk. Retention operators must
coordinate with that lease and preserve release/rollback artifacts. Older
helpers and arbitrary SMB clients do not honor the shared lease; stop or
upgrade those writers before relying on aggregate enforcement. Links, reparse
points and ambiguous file types fail closed. No automatic retention, deletion,
or claim of physical disk reclamation is made by the staging helper.

### Aggregate staging capacity and retention qualification (2026-12-11)

63 historical Windows release directories relocated by same-share non-overwriting rename, with durable per-directory inventory journal and post-move exact path, size and modification-time comparison. No file contents deleted. Active staging reduced from 2,355,433,049 logical bytes to 690,765,248 bytes; 1,664,667,864 bytes relocated. The installed release, recent lease-protected releases, previous rollback release and Linux package remained in staging. Historical packages are not newly qualified by relocation. This is staging capacity recovery, not physical NAS space reclamation.

Independent tooling source local 0155bd208b029f23d36dccbc1ea02557dfaec2b2, published e356747d556a9081f1548199ec59f6de3067cbf4, exact tree 6d1389e735b32bf497e035817ef1561ae1776a95. Added aggregate capacity enforcement, shared publication lease, exact accounting of resumable partials and final pre-publication recheck. Final Linux 34 collected, 33 passed, one Windows-only skipped; Windows 34 collected, 33 passed, one symlink-privilege skipped; zero failures. Actual authenticated Windows SMB isolated harness passed separate-process different-commit contention, aggregate one-byte-over-budget refusal, exact-fit publication, partial resume, conflict refusal, idempotent verification and isolated cleanup. No production package or data modified. Existing older stagers must be retired or coordinated with shared lease. No physical NAS crash-durability claim. Eight exact synthetic native screenshots extracted with archive and per-file digest checks into private visual review folder; no new owner visual approval or physical pointer qualification. Windows interactive helper remains discovery-only, not configured/enrolled. Application candidate, binaries and prior 488-test application regression unchanged. Actual application release gates remain open.
