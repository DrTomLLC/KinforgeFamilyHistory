# Kinforge feature inventory and freeze ledger
2026-12-07. Initial tracked inventory under PRODUCT-STANDARD.md. This is a living minimum inventory, not an exhaustive competitive matrix or a percentage denominator. Parent workstreams remain OPEN. Internal integrity freezes are narrower than competitive superiority claims.

## Frozen internal invariants
| Group | Acceptance gate | Implementation | Evidence | State |
|---|---|---|---|---|
| KF-14.01 | Restore valid native SQLite snapshot to new DB; exact archive after independent NAS restore; refuse existing destination and preserve bytes | kinforge_storage/src/backup.rs; CLI backup restore | Installed Windows 5a5a828; prior locked suite 309 passed; fresh private candidate NAS backup and restored archive exact SHA256 equality; existing destination refusal exit 1 and unchanged hash | FROZEN (Windows CLI invariant only) |
| KF-03.01 | Preserve managed source bytes and explicit association; extract exact bytes to new file; refuse existing destination without mutation | kinforge_app/src/lib.rs; kinforge_storage/src/originals.rs; CLI media preserve/extract | Installed Windows 5a5a828; prior locked suite; fresh actual derivative-register preserve/extract checksum equality, association and record readback; existing destination refusal exit 1 and unchanged hash | FROZEN (managed supported-size file invariant only) |

| KF-07.01a | Native mesh shader, lighting and depth-buffer invariant on Zen Radeon 880M; actual family renderer produces visible geometry without draw-order dependence | kinforge_ui_desktop/src/spatial_mesh.rs; native_mesh_qa and native_family_qa examples | 9b6558a installed and started; isolated native occlusion capture PASS; real private archive native captures PASS at 1800x1200 and 2880x1800 physical framebuffer; geometry regressions pass | FROZEN (Zen native renderer invariant only) |

These already-deployed internal invariants were freshly exercised. They do not freeze viewers, large-document support, entire archive workflows, overall backup product, or competitive workstreams. Existing live WAL backup, non-destructive restore, corrupt-original and managed-byte integrity regression tests remain mandatory. Reopen on regression. No native GPU or desktop interaction claim applies to CLI-only gates. Comparative benchmarking remains open.

## Active inventory and acceptance criteria
| Group | Capability and gate | State |
|---|---|---|
| KF-01.01 | Original/derivative classification, independent assertions/conflicts; no promotion without review | IMPLEMENTED; broader proof lifecycle open |
| KF-01.02 | Source independence, correlation, negative evidence, hypotheses, revisions, proof arguments and GPS workflow | PLANNED |
| KF-02.01 | People/roles/families/participants/dates and uncertainty; preserve alternatives | PARTIAL |
| KF-02.02 | Historical names, calendars, jurisdictions, households and witnesses | PLANNED |
| KF-03.02 | Persistent catalog, duplicate/replay/changed-file handling; real archive and 10k-file qualification | PARTIAL |
| KF-03.03 | Unified viewer, PDF/TIFF/microfilm, thumbnails, comparison, page/region annotations and search; immutable bytes | PARTIAL |
| KF-03.04 | Source-driven transcription, translation, OCR/HTR review and evidence links | PARTIAL |
| KF-04.01 | Actual register acquisition with statuses retained, task candidates, no speculative links; exact export/restore | QUALIFIED IN STAGING; promotion pending |
| KF-04.02 | Global faceted indexed search, phonetic/fuzzy/historical variants, p95 benchmark | PLANNED |
| KF-04.03 | Smart collections, saved queries, logs, acquisition, task dependencies and identity resolution | PARTIAL |
| KF-05.01 | Premium responsive workspace; light/dark, navigation, keyboard, accessibility; owner visual acceptance | PARTIAL; native acceptance blocked |
| KF-05.02 | Render primary workflows at 900x600, 1440x960 and large viewport; native pointer QA | PARTIAL |
| KF-06.01 | Family/ancestry/descendant/pedigree layouts; portraits, dates, evidence, no clipping/overlap | PARTIAL |
| KF-06.02 | Fan/hourglass/kinship/network/timeline, semantic zoom, multi-path search, vector output | PLANNED |
| KF-07.01 | Genuine GPU 3D scene, picking, depth, label LOD, frame-time benchmark and accessible fallback | PARTIAL; native solid mesh core qualified on Zen, precise analytic sphere picking tested; full performance and native interaction pending |
| KF-07.02 | Virtual globe, timeline scrubber and linked events; native rendering with horizon-clipped modern geographic overlays | PARTIAL; native actual-data capture PASS; physical interaction, migration visualization, distinct viewport and performance qualification outstanding |
| KF-08.01 | Sourced location/precision, chronological events and migration | PARTIAL |
| KF-08.02 | Licensed historic overlays, temporal jurisdictions, offline maps, georeferencing, exports | PLANNED |
| KF-09.01 | Individual/family proof reports, charts, citations, tested print/PDF layout | PARTIAL |
| KF-09.02 | Books, register/Ahnentafel, images, bibliography, indices, privacy | PLANNED |
| KF-10.01 | GEDCOM5.5.1/7/GEDZIP/CSV and native archive; round-trip loss reporting | PARTIAL |
| KF-10.02 | Authorized competitor imports, previews, mapping and reconciliation | PLANNED |
| KF-11.01 | Permissioned DNA match/segment/cM imports, uncertainty and privacy | PLANNED |
| KF-11.02 | Chromosome viewer, clustering, triangulation, inheritance, endogamy | PLANNED |
| KF-12.01 | Local AI reading/translation/extraction with source-region citations and review | PLANNED |
| KF-12.02 | Local hypothesis/proof assistance, model provenance, derivative photo enhancement | PLANNED |
| KF-13.01 | Authorized provider adapters and offline integration | PLANNED |
| KF-13.02 | Conflict-aware collaboration, sync, roles and additional platforms | PARTIAL |
| KF-14.02 | WAL, migrations, recoverable operations, corruption/crash resilience and rollback | PARTIAL; SPDE foundation previously qualified |
| KF-14.03 | 100k-person latency, 1m stress where feasible, 10k archive catalog, 60fps target | PLANNED |
| KF-14.04 | Build capacity, bounded caches, release lifecycle, privacy and deployment | IN PROGRESS; owner-overridden percentage gate; measured absolute headroom |

## Competitive traceability
See PRODUCT-STANDARD.md for dated source references. Documentation comparison is not hands-on qualification. Primary targets: KF-01/04 Legacy, RootsMagic, Family Historian and academic reference managers; KF-02/10 Gramps and GEDCOM standards; KF-03/12 archival viewers and Heredis; KF-05/06 Heredis, MacFamilyTree and Family Historian; KF-07 MacFamilyTree and specialist 3D/GIS; KF-08 MacFamilyTree and historical GIS; KF-09 FTM, Heredis and Family Historian; KF-11 MyHeritage and genetic tools; KF-13 Ancestry, FamilySearch, FTM, Gramps and webtrees; KF-14 all comparable local products. Version-specific scenario comparisons, measured tradeoffs and superiority evidence remain required.

## Execution evidence and blockers
Baseline installed application: 5a5a828ab8b58fe8b0ee1b28de1d1c9f88a17123. Product standard baseline: ba67b04d56f2bdeaef0dce36038a01d50e953638.
Current qualification: independent verified private research candidate with exact preservation of established genealogy; proposed investigation tasks only. Evidence retained privately on NAS and workstation, referenced by SPDE checkpoint. No private records, IDs, originals or render captures in Git. Candidate not promoted; active user session preserved.
Zen C: 47.39 GiB free of 952.76 GiB at preflight (4.97%), below mandatory 20% even before projected build use. No new compile or application source changes. Staged evidence 26.3 MiB retained for review and reproducibility; no unrelated deletion or valid-backup deletion. Alternative authorized build capacity must meet policy; no bypass of resource gate.
Native desktop inspection unavailable in previous qualification; owner visual acceptance open. Next executable: reconcile eligible build storage and implement source/region research workflow and native visual reconstruction. Advance independent private research and qualification while build is blocked.

2026-12-07 owner directive: proceed with native Zen builds despite the previous percentage rule. Existing bounded cache reused, actual physical free capacity checked. No unrelated file deletion or paid resources. Earlier capacity entry is historical, not an active blocker.

2026-12-07: KF-07.01a scope freeze is restricted to the demonstrated Windows Radeon 880M rendering invariant. Parent KF-07.01 remains open; ray selection is analytic sphere intersection (not exact triangle or tube occlusion), native pointer acceptance, sustained large-graph performance, distinct large viewport and professional visual acceptance remain outstanding. Private QA uses a read-only archive in memory, no live research data committed.

2026-12-07: KF-07.02 advanced in 2f7b5de. Native globe verified in private actual-research QA using four coordinate references; timeline controls and projection tests passed in the build. Not frozen. Modern reference coastline is not historical cartography. Nearby locations may overlap, selectable in list; geographic globe currently has no movement arcs or historical overlays. 23.46 ms p95 warm redraw on Zen at 2880x1800; 60 FPS target not met. Existing KF-07.01a native renderer invariant unchanged in scope.

2026-12-07: KF-01.01/KF-01.02 comparative evidence studio advanced with a read-only recorded-alternatives matrix. Separate supported/rejected/unresolved assertion totals, distinct source records per normalized value, and explicit non-independence/non-confidence caveat; original assertions unchanged. A source may support multiple alternatives. Regression and optimized workspace suite passed (319 passed, 2 opt-in ignored); formatting, strict workspace Clippy, and RustSec audit passed. Locked serde_json advanced to 1.0.157 to remediate RUSTSEC-2026-0649 and RUSTSEC-2026-0650. Native comparison component rendered with fictional and private staged read-only fixtures; patched dependency build produced identical private framebuffers at 1800x1200 and 2880x1800. No production database changes. Parent proof workflow remains open: source independence, original-image comparison, proof narratives, physical pointer and owner visual acceptance. No new freeze.

2026-12-07: KF-01/KF-03/KF-08 advanced by verified-original comparison, same-record overlap and source-preserving proof task snapshots, plus sourced, year-filtered historical vector overlays. Read-only document selection guards against unlinked media and bounds original sizes and PDF workers. GPS workplan and proof draft are not a conclusion. Historical vector format requires independently sourced geometry; no historical borders inferred. Regression suite 322 passed including 69 desktop tests, two opt-in ignored; formatting, strict workspace Clippy, RustSec audit and optimized binaries passed. Native evidence component captures inspected on an isolated private archive; original snapshot unchanged. Full two-pane document/PDF native interaction, actual sourced historical map package, physical pointer and owner acceptance remain open. Dedicated persistent source-lineage and hypothesis graph, live proof revisions, original raster registration and exhaustive proof lifecycle remain open. No database migration or new freeze.

2026-12-07: Persistent research cases (KF-01) implemented with schema 15 and archive 1.7. Append-only proof revisions, explicit hypothesis evidence links and reasoned lineage assessments, cycle/shared-ancestry rejection, five researcher-authored proof sections, historical source/claim snapshots, stale-save guard, protected person deletion, archive/manifest counts and additive conflict rejection. Desktop research-case editor and native proof QA example. 328 workspace tests passed (70 desktop), two opt-in ignored; locked optimized builds, formatting, strict workspace Clippy and RustSec audit passed. Verified SQLite snapshot/restore and exact legacy archive SHA256 preservation through schema migration on isolated staged copy; old CLI refused upgraded schema. Native proof editor initial presentation inspected at 1800x1200 and 2880x1800. Full interactive/expanded visual and owner acceptance remain open; no authentic historical raster package or raster georeferencing implemented. No production data migration or automatic proof certification. No new freeze.

2026-12-07: KF-08 advanced with a bounded, checksum-verified offline WGS84 affine historical raster loader and flat-map display, year visibility, source provenance, opacity and focus controls. Original USGS Passaic NJ 1900 1:125000 GeoTIFF obtained from TNM catalog (ScienceBase 5a8a35f8e4b00f54eb3dc5fb), reprojected from embedded NAD27 Polyconic to WGS84 with GDAL 3.12.2/Rasterio 1.5.2 in temporary preprocessing only. Original retained separately; native raster component rendered and inspected at 1800x1200 and 2880x1800. 330 workspace tests passed, 72 desktop; 2 opt-in ignored. Locked optimized build, strict Clippy, formatting and RustSec audit passed. No production DB changes. Actual owner pointer/backend remains discovery-only; full native interaction, production activation, 3D raster, additional period-specific packages/jurisdiction intervals and full KF-08 freeze remain open. External raster packages are separately backed up; no new freeze.
