# Michi Micro Server — K22-R3 Risk Register

- Baseline Micro Server HEAD: `b55573fdd3d596bc917a9433cdda5f85d291c6af` (tree `31fca5c125dd082d7685a4ec32ca2a13e59e277e`)
- Integration Branch: `k22-r3/main-integration-gate`
- Mobile Reference (read-only): `953c178c645f86eceb1dd44b7de27656d84556c3` (functional code `2e6cce12421b946de5afef0695c7d81ae39845d9`, APK 976)
- Michi Link Pin (read-only): `c21692c8a47e6d141df8d3a26fed619a1cc531ff` (`v1+r1.7.2+ml006-locked`)

## Confirmed Baseline Defects (K22-DEF-01 .. K22-DEF-10)

| ID | Priority | Owner | Current Status | Exact Code Observation & Resolution |
|---|---|---|---|---|
| K22-DEF-01 | P0 | R3-B01 / MSH01 | FIXED_VERIFIED | `crates/michi-api/src/access.rs::default_scopes_for_kind` now grants conservative read-only defaults only (`catalog.read`, `playback.read`, `queue.read`, `playlists.read`, `hub.read`). |
| K22-DEF-02 | P1 | R3-B04 / MSH02, I10 | FIXED_VERIFIED | Single-truth `R3_CONTRACT_BUNDLE/canonical_scopes_presets.json`, `k22_r3_contract_drift_tests.rs`, `K22_R3_LINK_SIGNOFF.md`, and `K22_R3_MOBILE_HANDOFF.md` enforce exact dot-notation `AccessScope::ALL` and 5 canonical `PresetProfile::ALL` names. |
| K22-DEF-03 | P1 | R3-C01, R3-C02 / MSH03 | FIXED_VERIFIED | `routes/v1/tracks.rs` now uses versioned bound opaque cursors (`cur1_*`), `X-Michi-Pagination-Truncated`/`Total-Tracks`/`Catalog-Revision` headers, indexed `catalog_albums` with `alb_v2_<24hex>`, and explicit `409 AMBIGUOUS_ALBUM_ALIAS`. |
| K22-DEF-04 | P0 | R3-A01 / MSH05 | FIXED_VERIFIED | `operation_idempotency_journal` (Migration 059) + in-process single-flight `Notify` + startup `IN_FLIGHT -> UNKNOWN` reconciliation (`409 OPERATION_OUTCOME_UNKNOWN`). |
| K22-DEF-05 | P0 | R3-A03 / MSH08 | FIXED_VERIFIED | `admit_aircat_push_session_atomic` runs in SQLite `BEGIN IMMEDIATE` with quota/disk margin checks and privacy-safe dedupe. |
| K22-DEF-06 | P0 | R3-A04 / MSH08 | FIXED_VERIFIED | Staging `.part_<safe_filename>`, `infer` + `lofty` container validation, SHA-256 verification, and atomic `fsync` + `hard_link` publish. |
| K22-DEF-07 | P0 | R3-A04 / MSH08 | FIXED_VERIFIED | Zero-overwrite `hard_link` publish with collision-safe suffixing and fail-closed path/symlink checks; existing audio files never overwritten. |
| K22-DEF-08 | P0 | R3-A05 / MSH08 | FIXED_VERIFIED | Durable `aircat_push_journal` (`INTENT -> PUBLISHED_FILE -> INDEXED`) reconciled cleanly on startup. |
| K22-DEF-09 | P1 | R3-A05 / MSH08 | FIXED_VERIFIED | `/music:ro` returns `202 IMPORT_PENDING` (`MUSIC_ROOT_READ_ONLY`); explicit `POST /api/v1/aircat/push/:sid/retry` + `MICHI_AIRCAT_IMPORT_ROOT` + `GET /api/v1/admin/aircat/roots` verified live in Docker. |
| K22-DEF-10 | P1 | R3-B05 / I01 | FIXED_VERIFIED | `webui-js/05-live-status.js::qhEvaluatePinCapability` rejects non-booleans (`"true"`, `"false"`, `0`, `1`, `null`, objects/arrays) as `contract_mismatch`, matching Mobile MS-PH10.4 (25/25 matrix PASS). |

## Adversarial Audit Findings (R3-ADV-01 .. R3-ADV-11)

| ID | Priority | Owner | Current Status | Exact Code Observation & Resolution |
|---|---|---|---|---|
| R3-ADV-01 | P0 | R3-B02 / MSH01 | FIXED_VERIFIED | `AuthenticatedPrincipal` parses and enforces fail-closed `ResourceAllowlist` (rejecting wildcards and unknown keys). |
| R3-ADV-02 | P0 | R3-B02, R3-B03 / MSH01, MSH02, MSH07 | FIXED_VERIFIED | `stream.read` separated from `catalog.read`; catalog browsing never grants audio streaming or AirCat pull. |
| R3-ADV-03 | P1 | R3-A01, R3-A02 / MSH04, MSH05, MSH10 | FIXED_VERIFIED | Single-tx `BEGIN IMMEDIATE` playlist CAS with two-phase position shift; CAS `expected_revision` on grant edits and atomic subset-only approval. |
| R3-ADV-04 | P1 | R3-C01, R3-C03 / MSH03, MSH04 | FIXED_SERVER_CLIENT_PENDING | Server emits bound opaque cursors and explicit `X-Michi-Pagination-Truncated: true` header; Mobile `LinkClient.fetchLibrary()` replacement handed off in `K22_R3_MOBILE_HANDOFF.md`. |
| R3-ADV-05 | P0 | R3-A03, R3-A04, R3-A05 / MSH08 | FIXED_VERIFIED | Resumable `PUT /api/v1/aircat/push/:sid/chunks/:offset`, `infer` + `lofty` validation (`415 INVALID_AUDIO_CONTENT`), persistent chunk ledger. |
| R3-ADV-06 | P1 | R3-D01 / W04 | FIXED_VERIFIED | 14 dead `.hero-atmosphere`/`.hero-equalizer`/`.hero-rings` DOM spans removed; `qhSelectHeroState()` covers all 10 explicit states. |
| R3-ADV-07 | P1/P2 | R3-D02, R3-D03, R3-D04 / W03, W05, W07, W09 | FIXED_VERIFIED | Adaptive slim mini-player reclaims 28px on inactive admin views; `#msh-access-grants-panel` wired to 5 real presets + CAS + policies + requests; effective alpha WCAG AA contrast verified (`>= 6.31:1` dark, `>= 5.19:1` light). |
| R3-ADV-08 | P2 | R3-D05, R3-D06 / W10, W11 | FIXED_VERIFIED | `static_files.rs` emits SHA-256 `ETag` + `304 Not Modified` + `Vary: Accept-Encoding`; JS hotspots split into 17 ordered single-owner modules (`08b-link-msh-access.js`, `12b-settings-peers.js`). |
| R3-ADV-09 | P0 | R3-E01 / C01, C04, C06 | FIXED_VERIFIED | Immutable `R3_SOURCE_CROSSWALK.json` (32 Gemini, 14 MSV-F, 16 MSV, 45 V), independent R2/R3 ledgers, and fail-closed `verify_k22_r3_certification.py` (`python3` + `-O` + 5/5 negative self-tests). |
| R3-ADV-10 | P1 | R3-E02, R3-E03 / I09, C02 | FIXED_VERIFIED | Real 100k-track/5k-album scale benchmark (`catalog_scale_100k.json`) and live HTTPS Mobile Gradle lab against Mobile `master` `8f526bc2` (incorporating MS-PH10.4). |
| R3-ADV-11 | P1 | R3-E04, R3-E05 / C05, C06 | FIXED_VERIFIED | Verified cumulative + per-track patches (`git apply --check` + exact `write-tree`), real v29/v58->v59 migration & rollback lab, and AMD64 Docker staging `.tar` + strict-TLS smoke test. |

## Newly Discovered Defects in R3 (R3-NEW-01 .. R3-NEW-05)

| ID | Priority | Owner | Status | Exact Code Observation & Resolution |
|---|---|---|---|---|
| R3-NEW-01 | P0 | R3-B02, R3-C04 / MSH01, MSH06 | FIXED_VERIFIED | WebSocket `/api/v1/events` now filters all outbound events by `AuthenticatedPrincipal` scopes, `target_principal_id`, and resource allowlist, terminating immediately on revocation. |
| R3-NEW-02 | P0 | R3-B02 / MSH01 | FIXED_VERIFIED | Legacy `/api/*` destructive/admin routes now enforce admin privilege checks; non-admin `UserSession` returns `403 Forbidden`. |
| R3-NEW-03 | P0 | R3-B02 / MSH01, MSH10 | FIXED_VERIFIED | `POST /api/v1/rooms/:id/play` requires `[PlaybackControl, OutputControl]`, `PUT/POST /api/v1/playback/output` requires `OutputControl`, `POST /api/v1/policy/lan` requires `AdminOnly`. |
| R3-NEW-04 | P1 | R3-A02, R3-C04 / MSH10 | FIXED_VERIFIED | `routes/v1/hub.rs`: Safe settings `PUT /api/v1/settings/safe` now rejects conflicting `If-Match` vs `expected_revision` and accepts all 9 canonical locales (`de,en,es,fr,it,ja,pt,ru,zh`). |
| R3-NEW-05 | P0 | R3-E03 / I08-I10, MSH05 | FIXED_VERIFIED | Caught live by real Mobile `R1732HomeMembershipLabTest`: `GET /api/v1/playback/state` serialized `"queue_id": null` when no active queue existed on a fresh server, crashing frozen Kotlinx `PlaybackStateDto.queueId: String = ""` with `JsonConvertException`. Fixed in `routes/v1/playback.rs` to emit `""` string while remaining strictly read-only, plus regression test in `k22_r3_adversarial_tests.rs`. |
