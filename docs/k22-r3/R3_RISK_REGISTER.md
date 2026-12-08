# Michi Micro Server — K22-R3 Risk Register

- Baseline Micro Server HEAD: `b55573fdd3d596bc917a9433cdda5f85d291c6af` (tree `31fca5c125dd082d7685a4ec32ca2a13e59e277e`)
- Integration Branch: `k22-r3/main-integration-gate`
- Mobile Reference (read-only): `953c178c645f86eceb1dd44b7de27656d84556c3` (functional code `2e6cce12421b946de5afef0695c7d81ae39845d9`, APK 976)
- Michi Link Pin (read-only): `c21692c8a47e6d141df8d3a26fed619a1cc531ff` (`v1+r1.7.2+ml006-locked`)

## Confirmed Baseline Defects (K22-DEF-01 .. K22-DEF-10)

| ID | Priority | Owner | Baseline Status | Exact Code Observation |
|---|---|---|---|---|
| K22-DEF-01 | P0 | R3-B01 / MSH01 | OBSERVED_CODE | `crates/michi-api/src/access.rs::default_scopes_for_kind` grants `PlaylistWrite`, `PlaybackControl`, `QueueWrite`, `SyncRead`, `SyncWrite` (and `AircatPull` for Home) whenever `device_access_grants` has no row (`None`). |
| K22-DEF-02 | P1 | R3-B04 / MSH02, I10 | OBSERVED_CODE | `K22_LINK_SIGNOFF_REQUEST.md`, `K22_MICRO_SERVER_TO_MOBILE_HANDOFF.md`, `MSH_SERVER_VALIDATION_MATRIX_V01_V45.md` use nonexistent colon scopes (`library:read`, `admin:access`, etc.) and presets (`read_only`, `listener`, `controller`, `contributor`, `admin`) instead of `AccessScope::ALL` (dot-notation) and `PresetProfile::ALL`. |
| K22-DEF-03 | P1 | R3-C01, R3-C02 / MSH03 | OBSERVED_CODE | `routes/v1/tracks.rs`: `tracks_handler` defaults to 500 with numeric `cursor: i64`; `albums_handler` and `album_detail_handler` call `list_albums_grouped` loading all albums into RAM; `deterministic_album_id` hashes only ASCII-lowercased title+artist and detail falls back to exact title match. |
| K22-DEF-04 | P0 | R3-A01 / MSH05 | OBSERVED_CODE | `routes/v1/playback.rs:460-496` & `playback_queue.rs:102-154`: `lookup_idempotency` and `record_idempotency` are separate non-atomic in-memory `RwLock<HashMap>` calls (TTL 300s, global max 256) with no `IN_FLIGHT` atomic reservation, no durable journal, and `"anonymous"` fallback. |
| K22-DEF-05 | P0 | R3-A03 / MSH08 | OBSERVED_CODE | `routes/v1/aircat_push.rs:300-352`: `sum_active_aircat_push_bytes` and `create_aircat_push_session` run outside a single transaction; `ADMITTED -> RECEIVING` lacks CAS; dedupe exposes `existing_track_id` to push-only callers. |
| K22-DEF-06 | P0 | R3-A04 / MSH08 | OBSERVED_CODE | `routes/v1/aircat_push.rs:835-882`: `tokio::fs::copy(&staged, &final_dest)` writes directly to final destination path without exclusive temp file, fsync, hash re-verification, or atomic no-replace publish. |
| K22-DEF-07 | P0 | R3-A04 / MSH08 | OBSERVED_CODE | `routes/v1/aircat_push.rs:837-847`: `if final_dest.exists()` check-then-copy TOCTOU with 8-char sha suffix can overwrite existing files on race or collision; symlink check precedes copy without no-follow open/publish. |
| K22-DEF-08 | P0 | R3-A05 / MSH08 | OBSERVED_CODE | `routes/v1/aircat_push.rs:884-954`: `upsert_track` (with empty metadata), `remove_dir_all(staging)` BEFORE `PUBLISHED` DB commit; crash leaves FS and DB permanently inconsistent. |
| K22-DEF-09 | P1 | R3-A05 / MSH08 | OBSERVED_CODE | `routes/v1/aircat_push.rs:705-714,765-875`: `IMPORT_PENDING` returns 202 with hardcoded `MUSIC_ROOT_READ_ONLY`, uses `music_paths.first()`, swallows DB errors via `.ok()`/`.unwrap_or(rec)`, and has no retry endpoint or root ID allowlist. |
| K22-DEF-10 | P1 | R3-B05 / I01 | OBSERVED_CODE | `webui-js/05-live-status.js:353-364`: `qhEvaluatePinCapability` still accepts `"true"`/`"false"` strings while Mobile MS-PH10.4 (`2e6cce12`) rejects strings as `INVALID`/`CONTRACT_MISMATCH`. |

## Adversarial Audit Findings (R3-ADV-01 .. R3-ADV-11)

| ID | Priority | Owner | Baseline Status | Exact Code Observation |
|---|---|---|---|---|
| R3-ADV-01 | P0 | R3-B02 / MSH01 | OBSERVED_CODE | `AuthenticatedPrincipal` in `access.rs:288-300` has no `resources` field; `resources_json` is serialized in admin API but never parsed or enforced fail-closed. |
| R3-ADV-02 | P0 | R3-B02, R3-B03 / MSH01, MSH02, MSH07 | OBSERVED_CODE | `access.rs:526-538` and `routes/v1/access.rs:106-111` grant `/api/v1/stream/*` and `/api/v1/hls/*` via `CatalogRead`, allowing raw original audio byte exfiltration with catalog-only scope. |
| R3-ADV-03 | P1 | R3-A01, R3-A02 / MSH04, MSH05, MSH10 | OBSERVED_CODE | `routes/v1/playlists.rs` performs non-transactional check-then-act (`check_playlist_version` -> write -> `bump_playlist_version`); `routes/v1/access.rs` lacks CAS on grant edits and atomic subset approval. |
| R3-ADV-04 | P1 | R3-C01, R3-C03 / MSH03, MSH04 | OBSERVED_CODE | Numeric `i64` cursor, mismatched endpoint limits, and Mobile `LinkClient.fetchLibrary()` sends unpaginated `GET /api/v1/tracks` which silently truncates at 500 tracks. |
| R3-ADV-05 | P0 | R3-A03, R3-A04, R3-A05 / MSH08 | OBSERVED_CODE | `aircat_push.rs` only supports single-body upload (no chunk/range resume checkpointing, no content format validation beyond file extension, no batch manifest). |
| R3-ADV-06 | P1 | R3-D01 / W04 | OBSERVED_CODE | `index.html:127-132` retains 16 dead `.hero-atmosphere` nodes; `06-library.js` Hero CTA only differentiates guest vs default and omits offline/checking/error/unconfigured/scanning/paused branches. |
| R3-ADV-07 | P1/P2 | R3-D02, R3-D03, R3-D04 / W03, W05, W07, W09 | OBSERVED_CODE | Inactive mini-player still occupies 48px on mobile admin views; residual Settings/Handoff/Services/Maintenance/Status layout, real grants panel, and effective alpha WCAG contrast require implementation and verification. |
| R3-ADV-08 | P2 | R3-D05, R3-D06 / W10, W11 | OBSERVED_CODE | `static/assets/michi-micro-server.png` (1,459,123 bytes), `static_files.rs` lacks `ETag`/`304`, and `08-link.js` (1,322 lines) / `12-settings.js` (905 lines) / `07-playback.js` (812 lines) / `11-sync-handoff.js` (741 lines) remain monolithic. |
| R3-ADV-09 | P0 | R3-E01 / C01, C04, C06 | OBSERVED_CODE | `K22_AUDIT_CROSSWALK.json`, `MSH_SERVER_LEDGER.json`, and `MSH_SERVER_VALIDATION_MATRIX_V01_V45.md` drifted severely from immutable R2 criteria (32 Gemini, 14 MSV-F, 45 V) and inflated scores. |
| R3-ADV-10 | P1 | R3-E02, R3-E03 / I09, C02 | OBSERVED_CODE | K22-R2 lab ran against Mobile `7f98a046` (APK 967), not MS-PH10.4 `953c178c`/`2e6cce12` (APK 976), and V15/V44 used 2,500 tracks instead of 100,000. |
| R3-ADV-11 | P1 | R3-E04, R3-E05 / C05, C06 | OBSERVED_CODE | C05/C06 remained `IN_PROGRESS` without verified local AMD64 `.tar`, exact `git write-tree` patch verification, or full migration/rollback test evidence. |

## Newly Discovered Defects in R3 Preflight (R3-NEW-*)

| ID | Priority | Owner | Status | Exact Code Observation |
|---|---|---|---|---|
| R3-NEW-01 | P0 | R3-B02, R3-C04 / MSH01, MSH06 | OBSERVED_CODE | `routes/v1/events.rs:281-426`: WebSocket `/api/v1/events` forwards raw `state.tx` broadcasts without `AuthenticatedPrincipal` scope filtering, `target_principal_id` isolation, or admin-event suppression (bypassing SSE `evaluate_event_for_principal`). |
| R3-NEW-02 | P0 | R3-B02 / MSH01 | OBSERVED_CODE | `auth.rs:759-794` & `lib.rs:3760-3837`: Legacy `/api/*` `auth_middleware` only checks `state.auth_sessions.validate(&token)` without verifying admin privileges on destructive endpoints (`DELETE /api/library/tracks`, `DELETE /api/tracks/:id`, `POST /api/library/scan`, etc.), allowing a `NonAdminUser` session to bypass v1 admin gates. |
| R3-NEW-03 | P0 | R3-B02 / MSH01, MSH10 | OBSERVED_CODE | `access.rs:739-745` & `routes/v1/rooms.rs:153-226`: `POST /api/v1/rooms/:id/play` only requires `OutputControl` (missing `PlaybackControl`) and mutates server `playback_engine` + `playback_output_selection` without resource check; `PUT/POST /api/v1/playback/output` requires `PlaybackControl` instead of `OutputControl`; `POST /api/v1/policy/lan` requires `HubRead` instead of `AdminOnly`. |
| R3-NEW-04 | P1 | R3-A02, R3-C04 / MSH10 | OBSERVED_CODE | `routes/v1/hub.rs:253-307`: Safe settings `PUT /api/v1/settings/safe` silently prefers `If-Match` over conflicting `expected_revision` body field (no 400 conflict check) and restricts `language` to `"en"|"es"` instead of all 9 canonical locales (`en,es,de,fr,it,ja,pt,ru,zh`). |
