# K22 Micro Server to Michi Music Mobile Interop Handoff (I04 / I08 / MSH)

- Target Repo (read-only from this sprint): `michi-music-mobile` (`7f98a046e307a3262d526f0ba61d078006387fad`, APK 967 / `4257549c`)
- Source Repo: `michi-micro-server` (`main`, K22-R2)
- Frozen Submodules Preserved: `vendor/michi-link` (`c21692c8a47e6d141df8d3a26fed619a1cc531ff`), `vendor/michi-music-stream` (`c7b80f588369cb02179ebbc987944ff40eb9248b`)

## 1. Contract Reconciliation Summary

1. **`POST /api/v1/pair/start` HTTP Status (`200 OK` vs `201 Created`) — Classified `DOCUMENTATION_DRIFT` (I04):**
   - Verified in Mobile `LinkClient.kt:856-861`: Mobile accepts any HTTP status `< 400` (`200 OK` works identically to `201 Created`).
   - Micro Server keeps wire `200 OK` to preserve backward compatibility with all deployed clients and R1.7.3.x tests. Mobile documentation (`CONTRACT_MATRIX.md`) may be aligned to `200 OK` in a subsequent Mobile sprint.
2. **Pin Capability Truth Parity (I01):**
   - Shared golden matrix published at `tests/e2e/fixtures/k22_capability_matrix.json` (21 cases).
   - WebUI `qhEvaluatePinCapability` (`05-live-status.js`) aligned 1:1 with Mobile `ServerInfoDto.kt` (`SERVER_CODE | CODE | PIN`, tri-state `pair_start_v1` boolean/string parsing, malformed non-object `features` -> `contract_mismatch`) and `ServerPinCapabilityPolicy.kt`.
   - Micro Server does NOT unilaterally emit `features.pair_start_v1` on the wire until `SB-01` signoff in `michi-link` (see `K22_LINK_SIGNOFF_REQUEST.md`).
3. **Multi-Controller Convergence & Queue Ownership (`MSV-F12`):**
   - `GET /api/v1/playback/state` is now strictly read-only (zero SQLite `INSERT` side effects) and additively includes `current_track` metadata and `signal_truth` (`output_target`, `active_receiver`, `playback_verified`, `source_of_truth`).
   - Mutating playback/queue commands (`POST /api/v1/playback/*`) accept optional `Idempotency-Key` header (or body `operation_id`), returning deterministic receipt replay on duplicate key and `409 IDEMPOTENCY_KEY_CONFLICT` when the same key is reused for a different command.
   - Mobile clients controlling the same server concurrently should send a stable per-action `Idempotency-Key`, subscribe to `/api/v1/events`, and resync via `GET /api/v1/playback/state` on any `events_lagged` SSE message.

## 2. New Michi Hub Server (MSH) Capabilities Ready for Mobile Adoption

All endpoints below are live in K22-R2, backwards-compatible with existing Mobile APK 967 calls, and fail closed under granular ACL (`MSH01`/`MSH02`):

| Area | Endpoint(s) | Mobile Compatibility / Adoption Notes |
| --- | --- | --- |
| Principal & ACL | `GET /api/v1/access/me`, `POST /api/v1/access/requests` | Returns resolved `principal_id`, `auth_kind`, `preset_profile`, `scopes[]`, `revoked`. Mobile should query `/access/me` after pairing/auth to gate UI controls honestly instead of guessing permissions. |
| Admin Access Grants | `GET/POST/PUT/DELETE /api/v1/admin/access/grants`, `GET/POST /api/v1/admin/access/requests/*`, `GET /api/v1/admin/access/audit` | Admin-only (`admin:access`). Supports 5 presets (`read_only`, `listener`, `controller`, `contributor`, `admin`) and instant revocation across HTTP and SSE. |
| Paginated Catalog & Albums | `GET /api/v1/tracks`, `GET /api/v1/albums`, `GET /api/v1/albums/:id`, `GET /api/v1/search` | Supports `limit`/`offset`, `page`/`pageSize`, and opaque `cursor` (max 500 per page) with `total`, `has_more`, `next_cursor`, `catalog_revision`. `/albums` uses deterministic `alb_<16hex>` IDs matching Mobile `ListResponse<AlbumDto>` & `AlbumDetailDto`. `/search` emits both `tracks` and `results` arrays. |
| Artwork Caching | `GET /api/v1/artwork/:id` | Emits strong SHA-256 `ETag`, honors `If-None-Match` -> `304 Not Modified`, strict image MIME allowlist (`image/jpeg`, `image/png`, `image/webp`, `image/gif`), 10 MiB cap, `X-Content-Type-Options: nosniff`. |
| Remote Playlists | `GET/POST /api/v1/playlists`, `GET/POST/PUT/DELETE /api/v1/playlists/:id`, `POST /api/v1/playlists/:id/tracks`, `GET /api/v1/playlists/:id/export` | Sanitized Track DTOs with `entry_id` and `position` (ZERO host `file_path` in JSON or M3U export). Optimistic concurrency via `version`, `ETag`, and `If-Match`/`expected_version` returning `409 PLAYLIST_VERSION_CONFLICT`. Accepts `POST` updates for Mobile `LinkClient` compatibility. |
| Reliable Scoped SSE | `GET /api/v1/events` | Never silently drops events on channel lag (emits explicit `events_lagged` resync or closes cleanly). Enforces live DB ACL re-validation, principal/scope filtering, and targeted single-principal termination upon revocation. |
| Bidirectional AirCat Push | `POST /api/v1/aircat/push/propose`, `GET /api/v1/aircat/push/:session_id`, `PUT /api/v1/aircat/push/:session_id/upload` (`application/octet-stream`), `POST .../commit`, `POST .../cancel` | Principal-owned durable state machine (`PROPOSED -> ADMITTED -> RECEIVING -> VERIFIED -> COMMITTING -> PUBLISHED | IMPORT_PENDING | FAILED | CANCELLED | EXPIRED`). Returns honest `202 Accepted` (`status: "IMPORT_PENDING"`, `code: "MUSIC_ROOT_READ_ONLY"`) when `/music` is mounted read-only (e.g. ZimaOS `:ro`). |
| Hub Summary, Activity & Safe Settings | `GET /api/v1/hub/summary`, `GET /api/v1/activity/my`, `GET/PUT /api/v1/settings/safe` | `/hub/summary` provides a sanitized Hub overview; `/activity/my` isolates each principal's AirCat pushes & sync uploads; `/settings/safe` exposes whitelisted delegatable fields with CAS (`409 SETTINGS_REVISION_CONFLICT`) and rejects security-critical fields with `403 FIELD_NOT_DELEGATABLE`. |

## 3. Open Physical Gate (`H20` / `MS-PH10`)

- Lab-level pairing, Home enrollment, mutual auth, revocation, and MSH backend suites pass 100% locally.
- Physical Android + ZimaOS pairing validation (`H20`) and physical root-cause confirmation of `MS-PH10` remain **OPEN / NO-GO** until an operator executes `docs/interop/k22/K22_OPERATOR_CAPTURE_RUNBOOK.md` and correlates real captures with `scripts/correlate_pairing_diagnostics.py`.
