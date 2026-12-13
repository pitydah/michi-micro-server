# K22-R3 Idempotency and Transactional State Contract (R3-A01, R3-A02)

## 1. Scope and Guarantees

K22-R3 eliminates all non-linearizable, RAM-only, and non-transactional state mutation paths identified in DEF-01, DEF-02, DEF-09, and ADV-05:

1. **SQLite-backed Linearizable Operation Idempotency (`R3-A01`)**
   - Storage table: `operation_idempotency_journal` (Migration 059, `crates/michi-db/src/r3_durability.rs`).
   - Primary key / uniqueness scope: `(principal_id, route_key, operation_key)`.
   - Request payload binding: canonical SHA-256 `payload_hash` of the normalized mutation request.
   - States: `IN_FLIGHT`, `COMMITTED`, `FAILED_RETRYABLE`, `UNKNOWN`.
   - In-process concurrency control: single-flight coordination via `tokio::sync::Notify` keyed by `(principal_id, route_key, operation_key)` in `crates/michi-api/src/routes/playback_queue.rs` so concurrent identical submissions wait for the single active execution instead of double-executing `NEXT`, `TOGGLE`, `APPEND`, `REMOVE`, `REORDER`, or `CLEAR`.

2. **Exact Status and Error Semantics**
   - **Identical key + identical `payload_hash` + `COMMITTED`**: replays the exact stored HTTP status and JSON response body with `replayed: true`, without executing the command a second time.
   - **Identical key + different `payload_hash`**: fails closed with `409 Conflict` (`IDEMPOTENCY_KEY_CONFLICT`) regardless of whether the first request is `IN_FLIGHT`, `COMMITTED`, or `UNKNOWN`.
   - **Cross-principal isolation**: `(principal_id, route_key, operation_key)` ensures Principal B cannot observe, hijack, or collide with Principal A's receipts.
   - **Crash / restart recovery**: on startup, `reconcile_idempotency_journal_on_startup()` transitions every stale `IN_FLIGHT` row to `UNKNOWN`. Any subsequent replay of an `UNKNOWN` key returns `409 Conflict` (`OPERATION_OUTCOME_UNKNOWN`) with authoritative current state snapshot and boot/revision metadata so the client reconciles instead of blindly retrying non-idempotent commands.
   - **Optimistic concurrency fencing (`expected_boot_id`, `expected_queue_revision`)**: stale revisions or mismatched server `boot_id` fail closed with `409 Conflict` (`QUEUE_REVISION_CONFLICT` / `STALE_BOOT_ID`) carrying current authoritative revision and `boot_id`.

3. **Transactional Playlist CAS (`R3-A02`)**
   - Implemented in `crates/michi-db/src/r3_durability.rs`:
     - `reorder_playlist_entries_cas`
     - `remove_playlist_entry_cas`
     - `add_playlist_track_cas` / `update_playlist_meta_cas`
   - Executed inside a single SQLite `BEGIN IMMEDIATE` transaction with optimistic CAS check on `playlists.version = expected_version`.
   - Reorder and remove operations apply a two-phase negative position shift (`position = -(position + 1_000_000)`) before writing final contiguous `0..N-1` positions, preventing intermediate `UNIQUE(playlist_id, position)` constraint failures while guaranteeing atomic rollback on any invalid entry ID or version mismatch.
   - Mismatched `expected_version` returns `409 Conflict` (`PLAYLIST_VERSION_CONFLICT`) with zero partial mutations and zero modification to audio files on disk.

4. **Safe Settings CAS (`R3-C03`)**
   - `PUT /api/v1/settings/safe` validates `If-Match` / `expected_revision`, rejects conflicting revisions with `409 Conflict`, rejects unknown/sensitive keys (never exposing tokens, PINs, TLS keys, or raw filesystem paths), and accepts all 9 canonical WebUI locales (`de`, `en`, `es`, `fr`, `it`, `ja`, `pt`, `ru`, `zh`).

## 2. Covered Mutation Endpoints

| Endpoint | Idempotency / CAS Mechanism | Failure / Conflict Code |
|---|---|---|
| `POST /api/v1/playback/command` | `operation_idempotency_journal` + single-flight + `expected_boot_id` | `409 IDEMPOTENCY_KEY_CONFLICT`, `409 OPERATION_OUTCOME_UNKNOWN`, `409 STALE_BOOT_ID` |
| `POST /api/v1/queue/items` | `operation_idempotency_journal` + `expected_queue_revision` | `409 QUEUE_REVISION_CONFLICT`, `409 IDEMPOTENCY_KEY_CONFLICT` |
| `DELETE /api/v1/queue/items/:item_id` | `operation_idempotency_journal` + `expected_queue_revision` | `409 QUEUE_REVISION_CONFLICT` |
| `POST /api/v1/queue/reorder` | `operation_idempotency_journal` + `expected_queue_revision` | `409 QUEUE_REVISION_CONFLICT` |
| `DELETE /api/v1/queue` | `operation_idempotency_journal` + `expected_queue_revision` | `409 QUEUE_REVISION_CONFLICT` |
| `POST /api/v1/playlists/:id/play` | `operation_idempotency_journal` + `PlaybackControl` + `QueueWrite` | `403`, `404`, `409` |
| `POST /api/v1/playlists/:id/entries/reorder` | Single-tx `BEGIN IMMEDIATE` CAS + two-phase shift | `409 PLAYLIST_VERSION_CONFLICT` |
| `DELETE /api/v1/playlists/:id/entries/:entry_id` | Single-tx `BEGIN IMMEDIATE` CAS + compaction | `409 PLAYLIST_VERSION_CONFLICT`, `404` |
| `PUT /api/v1/settings/safe` | Revision CAS (`If-Match` / body) + strict allowlist | `409 SETTINGS_REVISION_CONFLICT`, `400` |

## 3. Verification Mapping

- `crates/michi-api/tests/k22_r3_adversarial_tests.rs`:
  - Concurrent duplicate `operation_key` executes once (no double `NEXT` / `APPEND`).
  - Reused `operation_key` with altered payload returns `409 IDEMPOTENCY_KEY_CONFLICT`.
  - Simulated crash (`IN_FLIGHT` left in SQLite) reconciles on startup to `UNKNOWN` and returns `409 OPERATION_OUTCOME_UNKNOWN`.
  - Concurrent playlist reorder CAS: one succeeds (`version + 1`), stale version returns `409`, positions remain contiguous `0..N-1` without gaps or duplicates.
