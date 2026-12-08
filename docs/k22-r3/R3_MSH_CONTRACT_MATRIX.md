# K22-R3 Single Contractual Truth — MSH Scopes, Presets, Policies & Endpoints

- **Authoritative Code Registry**: `crates/michi-api/src/access.rs`
- **Machine-Readable Contract Bundle**: `docs/k22-r3/R3_CONTRACT_BUNDLE/canonical_scopes_presets.json`
- **Automated Drift Gate**: `crates/michi-api/tests/k22_r3_contract_drift_tests.rs`
- **Michi Link Pin Status**: `vendor/michi-link` remains frozen at `c21692c8a47e6d141df8d3a26fed619a1cc531ff` (`v1+r1.7.2+ml006-locked`, `SB01 = SIGNOFF_PENDING`).

## 1. Canonical Scopes (21 Total: 18 Delegatable, 3 Admin-Only)

All scopes use dot-delimited lowercase identifiers. Legacy colon scopes (`catalog:read`, `playback:control`, etc.) and unapproved aliases are rejected fail-closed (`400 INVALID_SCOPE`).

- **Delegatable (18)**: `catalog.read`, `stream.read`, `playlist.read`, `playlist.write`, `playback.read`, `playback.control`, `queue.write`, `output.read`, `output.control`, `rooms.manage`, `aircat.pull`, `aircat.push`, `sync.read`, `sync.write`, `hub.read`, `library.maintenance`, `settings.read`, `settings.write.safe`.
- **Admin-Only (3)**: `device.manage`, `security.admin`, `maintenance.admin`.
- **Separation of `stream.read` vs `catalog.read` (R3-B02)**: `catalog.read` grants metadata browsing (`/api/v1/tracks`, `/api/v1/albums`, `/api/v1/search`, `/api/v1/artwork/:id`), NEVER audio bytes. Audio streaming (`/api/v1/stream/:id`, `/api/v1/tracks/:id/stream`, `/api/v1/hls/*`) requires explicit `stream.read`; raw file downloads (`/api/v1/download/:id`, `/api/v1/aircat/*`) require Home session (or Admin on `/download`) plus `aircat.pull`.

## 2. Canonical Preset Profiles (5 Total)

Only the 5 canonical presets below are valid; invented aliases (`read_only`, `listener`, `controller`, `contributor`, `admin`, `full_remote`, `remote_control`) are rejected fail-closed (`400 INVALID_PRESET_PROFILE`):

| Preset | Expanded Canonical Scopes |
| :--- | :--- |
| `library_only` | `catalog.read`, `hub.read`, `playback.read`, `playlist.read` |
| `music_control` | `catalog.read`, `hub.read`, `output.control`, `output.read`, `playback.control`, `playback.read`, `playlist.read`, `queue.write` |
| `playlist_collab` | `catalog.read`, `hub.read`, `playback.read`, `playlist.read`, `playlist.write` |
| `transfers` | `aircat.pull`, `aircat.push`, `catalog.read`, `hub.read`, `playlist.read`, `sync.read`, `sync.write` |
| `limited_manage` | `catalog.read`, `hub.read`, `library.maintenance`, `output.control`, `output.read`, `playback.read`, `playlist.read`, `rooms.manage`, `settings.read`, `settings.write.safe` |

## 3. Default Policy for Fresh Principals & Global Hub Policies (R3-B01)

- Freshly paired PIN devices and ungranted Home members receive strictly conservative read-only defaults (`hub.read`, `catalog.read`, `playlist.read`, `playback.read`) — zero mutations, zero `stream.read`, zero `aircat.pull`/`aircat.push`, zero `sync.*`.
- Admin-approved Home enrollments (`home_enrollment_approve_handler`) explicitly materialize durable grants matching the admin-approved role without elevating unapproved devices.
- Global Hub Policies (`GET/PUT /api/v1/admin/access/policies`) can disable delegated capabilities (`remote_control_enabled`, `remote_catalog_enabled`, `aircat_pull_enabled`, `aircat_push_enabled`, `sync_delegation_enabled`, `safe_settings_delegation_enabled`) globally without mutating or deleting individual grants (`403 GLOBAL_POLICY_DISABLED`).

## 4. Fail-Closed Resource Allowlists (`resources_json`, R3-B02)

Allowed keys only: `playlists`, `outputs`, `rooms`, `destination_roots`, `aircat_assets`.
Unknown keys, non-array values, empty strings, or wildcard values (`"*"`) are rejected at admin write (`400 INVALID_RESOURCES`) and fail closed (`503 ACL_STORE_CORRUPT`) if corrupted in SQLite.

## 5. Durability, CAS & Catalog Scale Contracts (R3-A01..A05, R3-C01..C04)

- **Linearizable Idempotency (R3-A01)**: Backed by SQLite `operation_idempotency_journal` (`BEGIN IMMEDIATE` + in-process single-flight `Notify`), scoped by `(principal_id, server_identity, namespace, operation_key)`. Stale `IN_FLIGHT` entries from prior crashes transition to `UNKNOWN` -> `409 OPERATION_OUTCOME_UNKNOWN`.
- **Playlists CAS & Entry IDs (R3-A02)**: Single-transaction `BEGIN IMMEDIATE` mutations with `If-Match`/`expected_version` (`409 PLAYLIST_VERSION_CONFLICT`), two-phase position shift avoiding `UNIQUE(playlist_id, position)` collisions, unambiguous `DELETE /api/v1/playlists/:id/entries/:entry_id`, `entry_ids` reorder, and `POST /api/v1/playlists/:id/play`.
- **AirCat Push (R3-A03..A05)**: Atomic quota/session admission (`BEGIN IMMEDIATE`), privacy-safe dedupe, resumable chunks (`PUT /api/v1/aircat/push/:sid/chunks/:offset`), real `infer` + `lofty` audio container validation, atomic zero-overwrite `hard_link` publication, durable `aircat_push_journal` (`INTENT -> PUBLISHED_FILE -> INDEXED`) reconciled on startup, and explicit `POST /api/v1/aircat/push/:sid/retry` for `IMPORT_PENDING`.
- **Scalable Catalog & Indexed Albums (R3-C01..C02)**: Monotonic `catalog_seq` (`cat-seq-{seq}-n-{total}`), versioned bound cursors (`cur1_<base64url>`) enforcing `409 STALE_CURSOR` and `400 INVALID_CURSOR`, `X-Michi-Pagination-Truncated` header on default unbounded cap, indexed `catalog_albums` with collision-free `alb_v2_<24hex>` IDs and explicit `409 AMBIGUOUS_ALBUM_ALIAS` (zero arbitrary title fallback), and `Vary: Authorization` on `/api/v1/artwork/:id`.
