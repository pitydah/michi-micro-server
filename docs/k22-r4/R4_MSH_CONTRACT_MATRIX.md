# K22-R4 MSH Live-Router Contract Matrix (`R4-B03`)

All routes, methods, scopes, and JSON payloads below are derived directly from the live Axum router (`crates/michi-api/src/lib.rs`, `access.rs`, `routes/v1/*`) and verified by live-captured fixtures in [`docs/k22-r4/R4_CONTRACT_BUNDLE/`](file:///home/cristian/michi-micro-server/docs/k22-r4/R4_CONTRACT_BUNDLE/) via `k22_r4_gate_g2_g3_tests::test_r4_b03_b05_live_router_contract_capture_and_full_acl_matrix`.

This document explicitly resolves all K22-R3 contract drift findings (`R3-DEF-06` and `R3-DEF-07`):
- `next_cursor` is a legacy numeric `i64 | null` offset; the canonical HMAC-SHA256 authenticated keyset cursor is **`next_cursor_token`** (`cur2_<base64url_payload>.<base64url_mac>` | `null`).
- Strict PIN capability flag (`features.pair_start_v1`) remains **omitted** from `GET /api/v1/server/info` while `SB01 = SIGNOFF_PENDING` (never emitted unilaterally, never `null` or `false` by omission). Consumers distinguish `absent -> UNKNOWN` (explicit user action allowed per policy), `false -> UNSUPPORTED`, `true -> SUPPORTED`, and non-boolean -> `CONTRACT_MISMATCH`. `POST /api/v1/pair/start` remains operational.
- Playlist write scope is singular **`playlist.write`** (requiring `playlist.read`).
- Canonical playback/home paths are `/api/v1/playback/state`, `/api/v1/playback/control`, `/api/v1/queue`, `/api/v1/queue/items`, `/api/v1/home/enrollment/:request_id/status`, `/api/v1/aircat/status`.
- `GET /api/v1/playback/state` always serializes `queue_id` as a `string` (empty `""` when no active queue exists, preserving Mobile Kotlinx `PlaybackStateDto.queueId: String = ""` without mutating SQLite on GET).

## Canonical Route & Auth Contract Table

| Route | Method | Auth / Scope | Pagination / Concurrency | Live Fixture |
|---|---|---|---|---|
| `/api/v1/server/info` | `GET` | Public | `auth.strategy = "SERVER_CODE"`; `features.pair_start_v1` omitted while `SB01 = SIGNOFF_PENDING` | `server_info.fixture.json` |
| `/api/v1/tracks` | `GET` | `catalog.read` | `cur2_*` HMAC keyset seek (`next_cursor_token`), single-snapshot `catalog_revision`, legacy numeric `next_cursor`, `X-Michi-Pagination-Truncated` | `tracks_page.fixture.json` |
| `/api/v1/albums` | `GET` | `catalog.read` | `cur2_*` HMAC keyset seek over `catalog_albums`, dual `items`/`albums` keys | `albums_page.fixture.json` |
| `/api/v1/albums/:id` | `GET` | `catalog.read` | `alb_v2_*` canonical ID; `409 AMBIGUOUS_ALBUM_ALIAS` on ambiguous legacy alias | Verified in `test_r4_c01_to_c05` |
| `/api/v1/search` | `GET` | `catalog.read` | `cur2_*` HMAC-authenticated cursor bound to normalized query `q` | Verified in `tracks.rs` |
| `/api/v1/playlists` | `GET` / `POST` | `playlist.read` / `playlist.write` | SQL paged list; CAS version & `entry_id` duplicate support | Verified in `test_r4_c01_to_c05` |
| `/api/v1/playback/state` | `GET` | `playback.read` | Strictly read-only, string `queue_id`, Signal Truth projection | `playback_state.fixture.json` |
| `/api/v1/playback/control` | `POST` | `playback.control` | Linearizable `Idempotency-Key` / `operation_id` journal | Verified in `test_r4_a05` |
| `/api/v1/queue/items` | `POST` | `queue.write` | Linearizable `Idempotency-Key`, optimistic `expected_queue_version` | Verified in `test_r4_a05` |
| `/api/v1/events/sse` | `GET` | `hub.read` | Per-principal filter, revocation termination, explicit `events_lagged` resync frame | Verified in `test_r4_c01_to_c05` |
| `/api/v1/aircat/status` | `GET` | Home/Admin + `hub.read` | Minimal projection (`stats: null`, `pending_enrollments: null`) for non-admin Home | `aircat_status_home_minimal.fixture.json` |
| `/api/v1/aircat/manifest` | `GET` | Home/Admin + `aircat.pull` | Strict TLS + `aircat.pull` scope + global `aircat_pull_enabled` | Verified in `test_r4_a01` |
| `/api/v1/aircat/push/*` | `POST`/`PUT` | Home/Admin + `aircat.push` | 6-phase durable intent journal + `PublicationFence` + zero-overwrite `hard_link` | Verified in `test_r4_a02..a04` |
| `/api/v1/access/me` | `GET` | Authenticated | Effective scopes, policies, and resource allowlist | `access_me.fixture.json` |
| `/api/v1/hub/summary` | `GET` | `hub.read` | Sanitized Hub overview, zero host filesystem path leakage | `hub_summary.fixture.json` |
| `/api/v1/settings/safe` | `GET` / `PUT` | `settings.read` / `settings.write.safe` | CAS `expected_revision`, 9-locale allowlist | Verified in `test_r4_c01_to_c05` |
| `/api/v1/activity/my` | `GET` | Authenticated | Strictly owner-scoped transfer & sync activity history | Verified in `test_r4_c01_to_c05` |
| `/api/v1/admin/access/audit` | `GET` | Admin only | Global ACL audit trail (403 for non-admin) | Verified in `test_r4_c01_to_c05` |
| `/api/v1/audit/log` | `GET` | Admin only | Global system audit log (403 for non-admin) | Verified in `test_r4_c01_to_c05` |
