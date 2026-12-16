# K22-R4 OpenCode Handoff — Michi Music Mobile (`425a2207`)

## Scope & Guardrails

- `michi-music-mobile` was inspected strictly read-only at `origin/master` HEAD `425a22074d4e5c550791470930269f0eca379ae5` (`docs(audit): close MB4-R4 and classify interoperability backlog`; local dirty checkout `ae66a4f8` left untouched). No files in `michi-music-mobile` were modified.
- Frozen protocol contract reference: `michi-link` `c21692c8a47e6d141df8d3a26fed619a1cc531ff` (`v1+r1.7.2+ml006-locked`).
- Wire truth below is verified directly against the live Axum router (`crates/michi-api/src/access.rs`, `routes/v1/access.rs`, `routes/v1/aircat_push.rs`, `routes/v1/tracks.rs`) and enforced by automated parity tests (`test_tp02_handoff_and_webui_preset_scope_parity` and `test_tp02_aircat_admin_filters_two_principals_grant_cas_and_4_route_pagination`).

## 1. Catalog Pagination & Lookup — Exact 4-Route Wire Truth (`R4-B01`, `R4-B02`)

Do **not** treat all four routes as having identical pagination semantics:

| Route | Pagination Mechanism | Query Params | Key Response Fields | Revision / Conflict Semantics |
| --- | --- | --- | --- | --- |
| `GET /api/v1/tracks` | True SQLite keyset seek (`cur2_*` HMAC-SHA256) + legacy numeric `offset` compat | `limit` (`1..=500`, default `500`), `cursor`, `offset`, `sort` | `tracks`, `items`, `total`, `limit`, `offset`, `has_more`, `next_cursor_token` (`cur2_*`), `next_cursor` (numeric compat), `catalog_revision` | Atomic `BEGIN DEFERRED` snapshot bound to `catalog_revision`; returns `409 STALE_CURSOR` when catalog changes between pages. |
| `GET /api/v1/albums` | True SQLite keyset seek (`cur2_*` HMAC-SHA256) + legacy numeric `offset` compat | `limit` (`1..=500`), `cursor`, `offset`, `sort` | `albums`, `items`, `total`, `limit`, `offset`, `has_more`, `next_cursor_token` (`cur2_*`), `next_cursor`, `catalog_revision` | Atomic `BEGIN DEFERRED` snapshot; album IDs use canonical `alb_v2_<24hex>`; returns `409 STALE_CURSOR` on catalog mutation. |
| `GET /api/v1/albums/:id` | Offset-based paged track list (NOT `cur2_*`) | `limit` (`1..=500`, default `500`), `offset` (`>= 0`, default `0`) | `album`, `tracks`, `total`, `limit`, `offset`, `has_more` | O(1) lookup by `alb_v2_*` or unique legacy alias `alb_<16hex>`; returns `409 AMBIGUOUS_ALBUM_ALIAS` (`details.candidates`) when a legacy alias matches multiple releases. |
| `GET /api/v1/search` | True 6-column SQLite keyset seek (`cur2_*` HMAC-SHA256 `search_v2`) + legacy numeric `offset` compat | `q`, `limit` (`1..=200`, default `50`), `cursor`, `offset` | `tracks`, `results`, `total`, `limit`, `offset`, `has_more`, `next_cursor_token`, `catalog_revision` (no numeric `next_cursor`) | Atomic `BEGIN DEFERRED` snapshot bound to `catalog_revision`; returns `409 STALE_CURSOR` on catalog mutation or authentic pre-upgrade `search_v1` cursor (`details.cursor_version_migrated = true`, while forged/mismatched/foreign tokens remain `400 INVALID_CURSOR`). |

- On `409 STALE_CURSOR`, clear the client cursor stack and restart from page 1.
- Never assume `GET /api/v1/tracks` without pagination returns the entire library (`default limit = 500`, `has_more` indicates remaining pages).
- **Sync Delta (`GET /api/v1/sync/manifest/delta`)**: Full snapshot mode streams all tracks from a single SQLite read snapshot in bounded 500-row keyset batches (no 5,000-track truncation). Incremental `since` mode enforces `change_journal.seq` boundaries and fails closed with `409 DELTA_WINDOW_EXCEEDED` when `> 500` changes occurred or `reset_required` when `since` predates journal pruning (including `since=0` after pruning).
- **Import Rollback & Backup Restore Fail-Closed Contracts**: `POST /api/v1/import/rollback/:session_id` returns `409 ROLLBACK_RECONCILIATION_REQUIRED` (preserving staging and `import_file_journal`) whenever an unproven/tampered file cannot be safely unlinked. `POST /api/v1/backup/restore` validates all playlist `owner_user_id` references before mutating the DB and fails closed with `422 MISSING_PLAYLIST_OWNER` on dangling owners; rotated/deleted shares never reactivate revoked codes.

## 2. Granular MSH Access Grants, Presets & Requests (`R4-A01`, `R4-D06`, `TP02`)

- **Authority Rule**: Consumers MUST query `GET /api/v1/access/me` and inspect `effective_capabilities`, `scopes`, `resources`, `policies`, and `denied_reasons`. Never reconstruct effective authority solely from a preset profile name.
- **Exact Preset Expansions** (`crates/michi-api/src/access.rs::PresetProfile::expand_scopes()`):
  - `library_only`: `hub.read`, `catalog.read`, `playlist.read`, `playback.read`
  - `music_control`: `hub.read`, `catalog.read`, `playlist.read`, `playback.read`, `playback.control`, `queue.write`, `output.read`, `output.control`
  - `playlist_collab`: `hub.read`, `catalog.read`, `playlist.read`, `playlist.write`, `playback.read`
  - `transfers`: `hub.read`, `catalog.read`, `playlist.read`, `aircat.pull`, `aircat.push`, `sync.read`, `sync.write`
  - `limited_manage`: `hub.read`, `catalog.read`, `playlist.read`, `playback.read`, `output.read`, `output.control`, `rooms.manage`, `library.maintenance`, `settings.read`, `settings.write.safe`
- **Resource Allowlist Semantics (`resources`)**:
  - Field omitted / `None`: no extra per-resource narrowing beyond granted scopes.
  - Explicit empty array `[]` (`Some(empty)`): **deny all** resources of that kind (fail-closed; never treated as wildcard).
- **Home AirCat Status vs Pull**:
  - `GET /api/v1/aircat/status` admits `HomeMember` (`hub.read`) with redacted `home_member_minimal` projection; `aircat.pull` remains gated by explicit grant + global policy (`aircat_pull_enabled`).
- **Self-Service Access Request (`POST /api/v1/access/requests`)**:
  - Request JSON (`CreateAccessRequestBody`): `{"scopes": [...], "preset_profile": "...", "reason": "...", "ttl_secs": 86400, "idempotency_key": "..."}` (also supports `Idempotency-Key` HTTP header).
  - Returns `201 Created` (`idempotent: false`) or `200 OK` on replay (`idempotent: true`) with `{"request": {...}, "idempotent": ...}`.
- **Admin Grant Mutation CAS (`PUT /api/v1/admin/access/grants/:principal_id`, `AdminOnly`)**:
  - Request JSON (`UpsertGrantBody`): `{"principal_id": "...", "auth_kind": "...", "scopes": [...], "preset_profile": "...", "resources": {...}, "expires_at": "...", "note": "...", "expected_revision": <i64>}` (also honors HTTP `If-Match: "grant-r<N>"`).
  - Stale revision returns HTTP `409 Conflict` with `error.code == "GRANT_REVISION_CONFLICT"` and `error.details == {"expected_revision": <i64>, "actual_revision": <i64>}`.

## 3. Durable AirCat Push & Operational Boundaries (`R4-A02..A04`, `CL04`, `TP02`)

- **Client Push Flow (`aircat.push` scope + `aircat_push_enabled` policy)**:
  - `POST /api/v1/aircat/push/propose` -> `PUT /api/v1/aircat/push/:id/chunks/:offset` -> `POST /api/v1/aircat/push/:id/commit`.
  - HTTP `202 Accepted` (`state: "IMPORT_PENDING"`) means staged on a read-only library root (`/music:ro`), **NOT published**. Clients MUST NOT display `202` as success.
  - Explicit retry: `POST /api/v1/aircat/push/:id/retry` with JSON body `{"destination_root_id": "import_0"}` -> `200 OK` (`state: "PUBLISHED"`).
  - **Non-Admin Root Discovery Limit (Adoption Pending)**: `GET /api/v1/admin/aircat/roots` and `GET /api/v1/admin/aircat/push/sessions` are strictly **`AdminOnly`**. Mobile non-admin principals MUST NOT call admin endpoints. Today, a non-admin client omits `destination_root_id` on `propose`, surfaces `202 IMPORT_PENDING` honestly, and either lets the operator retry via the WebUI Transfer Center or awaits a future authorized non-admin root-discovery contract.
- **Admin Operational Session Listing (`GET /api/v1/admin/aircat/push/sessions`, `AdminOnly`)**:
  - Exact query parameters (`AdminListPushSessionsQuery`): `status`, `principal_id`, `limit` (`1..=100`, default `50`), `offset` (`>= 0`, default `0`).
  - Returns `{"sessions": [...], "total": <i64>, "limit": <i64>, "offset": <i64>, "roots": [...]}` with zero host filesystem paths or secrets.

## 4. Versioned Queue, PIN & SB01 Boundary (`R4-A05`, `RESUME-01`)

- `GET /api/v1/queue` returns `queue_id`, `queue_version`, `server_boot_id`, `queue_degraded`, and `current_item_id`.
- `POST /api/v1/queue/items`, `POST /api/v1/queue/jump`, `PUT /api/v1/queue/reorder` enforce `expected_queue_version` + `server_boot_id` CAS and `Idempotency-Key` deduplication.
- `features.pair_start_v1` remains **omitted** while `SB01 = SIGNOFF_PENDING` (never emit `false`/`null`/string to signal absence). Mobile preserves its tri-state evaluator (`absent -> unknown`, `true -> supported`, `false -> unsupported`, non-boolean -> `contract_mismatch`).
- Never reuse expired/cancelled Home enrollment request IDs (`HOME_REQUEST_REUSED` -> `CLIENT_REUSED_REQUEST`).
- Verified against real `origin/master` `425a2207` Gradle suites (`R1732HomeMembershipLabTest`, `R1732PinLabTest`, `PairingDiagnosticsTest`, `HomePairingDecisionTest`, `:michi-link-client:testDebugUnitTest`). See `docs/k22-r4/R4_LAB_DIFFERENTIAL_REPORT.md` for TP04 Sync/DTO differential findings and exact client adoption requirements.
