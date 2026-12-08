# K22-R4 Risk Register and Residual Defect Tracking

- Integration Branch: `k22-r3/main-integration-gate` (PR #35 -> `main`)
- R4 Start HEAD: `43f99897161c1ec9ff26eb710eedc272c03b568f` (tree `69f573315afe8b188781fcc2d78096ecd713b7c7`)
- Failed CI Run: `47990415289` (job `147221043756`, merge commit `75e470c9e8118a7a785bd485aa529479a7448152`)
- Mobile Canonical Master (read-only): `0b0c3b70ba9c54b62158bf342165b29ae98a1620` (APK 990 code `501878163e8a664452363f83740f9eeb2891c009`)
- Michi Link Pin (read-only): `c21692c8a47e6d141df8d3a26fed619a1cc531ff`

## R4 Audit Defect Ledger (R3-DEF-01..07, R3-RES-01..04, R4-NEW-*)

| ID | Severity | Owner | Status | Exact Technical Root Cause & Required Closure |
|---|---|---|---|---|
| R3-DEF-01 | P0 | R4-A01 | REPRODUCED_CI | `s731_fase_e` failed on CI run `47990415289` (`403` vs `200` on `GET /api/v1/aircat/status`). Two combined flaws: (1) `route_policy_for` grouped read-only `/api/v1/aircat/status` under `AircatPull` transfer scope; (2) `upsert_device_access_grant` used deferred `BEGIN` (`SQLITE_BUSY` on WAL read-to-write upgrade under 2-vCPU CI contention) and `materialize_home_role_grant` swallowed errors via `let _ =` while auto-granting transfer scopes. Fix: separate `/api/v1/aircat/status` to `HubRead` + `HomeMember|AdminUser` with safe non-admin projection (redact `stats`/`pending_enrollments`, expose per-principal effective capabilities), upgrade grant DB writes to `BEGIN IMMEDIATE`, and preserve strict anti-rollback + `S731-T15/T16` rejection of PIN/QR tokens. |
| R3-DEF-02 | P0 | R4-A02/A03 | OBSERVED_CODE | `aircat_push.rs` wrote `INTENT` journal row with `None` destination paths before selecting candidate filename/temp path inside `spawn_blocking`. Crash between `hard_link` and `PUBLISHED_FILE` DB write left published file unidentifiable by recovery. |
| R3-DEF-03 | P0 | R4-A04 | OBSERVED_CODE | Last `ensure_principal_push_still_active` check ran before `spawn_blocking` `hard_link`, allowing a concurrent revocation to complete before publish without blocking it. Requires explicit linearizable publication/revocation barrier. |
| R3-DEF-04 | P1 | R4-B01 | OBSERVED_CODE | `tracks_handler` and `albums_handler` used `BoundCursorPayload.off` with `LIMIT OFFSET` while docs claimed O(log N) keyset pagination. Requires genuine keyset seek (`(sort_key, id) > (?, ?)`) for canonical `next_cursor_token` while preserving explicit legacy `offset`/`next_cursor` compatibility. |
| R3-DEF-05 | P1 | R4-B02 | OBSERVED_CODE | Catalog revision validation ran in a separate SQLite query prior to page fetch (TOCTOU window), and `cur1_*` used unauthenticated base64 without HMAC integrity. Requires single-snapshot read transaction + server-keyed HMAC-SHA256 authenticated versioned cursor token (`cur2_*`). |
| R3-DEF-06 | P1 | R4-B03 | OBSERVED_CODE | `K22_R3_MOBILE_HANDOFF.md` showed string `next_cursor` whereas live wire returns integer `next_cursor` (legacy) and string `next_cursor_token` (canonical). |
| R3-DEF-07 | P1 | R4-B03/B04 | OBSERVED_CODE | `K22_R3_MOBILE_HANDOFF.md` contained wire drift (`capabilities.pair_start_v1` vs `features.pair_start_v1`, `playlists.write` vs `playlist.write`, unverified route names `/playback/command`, `/hub/signal-truth`, `/home/enrollment/status`). Must generate exact contract registry and fixtures from live Rust router. |
| R3-RES-01 | P2 | R4-D09 | DOCUMENTED | Performance evidence only covered static ETag/304; lacked real cold/warm waterfall, FCP/LCP/CLS, long tasks, heap/DOM node count, and precomputed ETag/PNG audit. |
| R3-RES-02 | P2 | R4-D10 | DOCUMENTED | JS modularization reached 17 modules, leaving remaining hotspots in `07-playback.js`, `08-link.js`, `11-sync-handoff.js`, and `12-settings.js`. |
| R3-RES-03 | P1 | R4-E02 | DOCUMENTED | Playwright WebKit Linux was skipped on host due to missing `libicu74`/`libflite1`; must execute real WebKit Linux in official Playwright Docker container (and/or CI) while keeping Native Safari `NOT_RUN_EXTERNAL_PLATFORM`. |
| R3-RES-04 | P0 | R4-E01/E04 | REPRODUCED_CI | PR #35 CI failed; R3 ledgers predated CI failure and referenced suite names rather than per-criterion assertions. Must achieve terminal green PR #35 and `main` CI, regenerate exact-commit patches & AMD64 Docker TAR. |
| R4-NEW-01 | P0 | R4-A01/A06 | OBSERVED_CODE | `crates/michi-db/src/lib.rs::upsert_device_access_grant` and `revoke_device_access_grant` use deferred `pool.begin()` followed by SELECT then INSERT/UPDATE; under SQLite WAL contention this fails immediately with `SQLITE_BUSY` bypassing `busy_timeout`. Fix with `BEGIN IMMEDIATE`. |
