# K22-R4 AirCat Durability, Recovery & Revocation Fence Report (`R4-A02`..`R4-A05`)

## 1. Durable 6-Phase Publication Protocol (`R4-A02`)

`crates/michi-api/src/routes/v1/aircat_push.rs` + Migration 060 (`crates/michi-db/src/r4_hardening.rs`) eliminate the `R3-DEF-02` crash window where a process crash after `hard_link` and before `PUBLISHED_FILE` could leave an unrecorded destination file.

### State Transitions (Recorded in SQLite `aircat_push_journal` via `BEGIN IMMEDIATE`)
1. **`INTENT_RESERVED`**: Persisted BEFORE creating any temporary or destination file on disk; records `temp_rel_path`, `temp_dest_path`, `candidate_rel_path`, `attempt_seq = 1`, `expected_sha256`, `expected_size_bytes`.
2. **`TEMP_SYNCED`**: Exclusive temp file created inside destination `aircat_incoming` with `create_new(true)` + `O_NOFOLLOW` (Unix), bytes streamed with SHA-256 verification and `sync_all()`, then `TEMP_SYNCED` persisted outside the revocation fence.
3. **`PUBLISH_INTENT`**: Inside `PublicationFence`, BEFORE every `std::fs::hard_link` attempt (including collision fallback suffixes `{stem}_{sha8}.{ext}`, `_1.._64`), `candidate_rel_path`, `final_dest_path`, and incremented `attempt_seq` are durably persisted.
4. **`FILE_VISIBLE`**: Immediately after `hard_link` succeeds, temp file is unlinked, `aircat_incoming` directory is `fsync`ed, `device_inode` (`dev:ino`) is recorded, and `FILE_VISIBLE` is persisted before releasing `PublicationFence`.
5. **`INDEX_PENDING` -> `INDEXED`**: Single SQLite `BEGIN IMMEDIATE` transaction (`index_published_aircat_track_atomic`) inserts the track (refusing path overwrite on different hash), updates `catalog_albums`, sets journal `INDEXED`, and marks session `PUBLISHED` with receipt ID.
6. **Staging Cleanup**: Staging directory is deleted **ONLY** after durable receipt commit succeeds.

## 2. Durable Recovery, Safe Expiry & Quarantine (`R4-A03`)

- **Cursor-Paginated Journal Reconciliation FIRST**: `reconcile_aircat_push_journal` drains ALL unresolved journals (`INTENT`, `INTENT_RESERVED`, `TEMP_SYNCED`, `PUBLISH_INTENT`, `FILE_VISIBLE`, `PUBLISHED_FILE`, `INDEX_PENDING`) using keyset cursor pagination (`list_incomplete_aircat_push_journals_cursor`) in batches of 100, eliminating the legacy 200-row starvation cap.
- **Crash-After-`hard_link` Recovery**: If a row is in `PUBLISH_INTENT` and `final_dest_path` already exists as a verified non-symlink regular file matching exact `expected_size_bytes` and `expected_sha256`, startup recovery cleans up `temp_dest_path`, advances to `FILE_VISIBLE` -> `INDEXED`, and removes staging idempotently.
- **Non-Destructive Quarantine**: Corrupt or missing-target `FILE_VISIBLE`/`INDEX_PENDING` journals are marked `QUARANTINED` with `quarantine_reason` without deleting any existing files on disk.
- **Safe Expiry & Atomic Cancel**: `mark_expired_aircat_push_sessions_safe` runs AFTER journal reconciliation and never expires sessions in `VERIFIED`/`COMMITTING`/`IMPORT_PENDING`/`PUBLISHED` or holding any unresolved journal. `cancel_aircat_push_session_atomic` checks for unresolved journals and executes CAS `-> CANCELLED` inside `BEGIN IMMEDIATE` BEFORE deleting staging bytes.

## 3. Linearizable Revocation / Publication Fence (`R4-A04`)

- `AppState.publication_fence` (`PublicationFence`) enforces strict lock ordering (`global_policy` THEN `principal_lock(principal_id)`):
  - AirCat Push holds shared read guards ONLY across the microsecond atomic publish window (`PUBLISH_INTENT -> hard_link -> FILE_VISIBLE`), NEVER across multi-GB chunk transfer or playback.
  - Grant upsert/revoke (`routes/v1/access.rs`) and Home revocation (`routes/v1/receivers.rs`) hold exclusive per-principal write guards; global Hub policy updates hold the exclusive global-policy write guard.
  - Inside the publish fence, principal revocation, grant revision, global policy (`aircat_push_enabled`), destination root allowlist, and symlink-free destination parent are re-verified before `hard_link`.

## 4. Linearizable Idempotency (`R4-A05`)

- `ActiveQueueCoordinator::begin_idempotent_operation` (`crates/michi-api/src/playback_queue.rs`) registers and enables `tokio::sync::Notify::notified()` BEFORE querying SQLite `operation_idempotency_journal`, eliminating lost-wakeup races and pruning unused waiter entries so 100-way concurrent bursts execute exactly once with zero leaked map entries.

## 5. Verification Evidence

- `k22_r4_adversarial_tests::test_r4_a02_durable_aircat_publish_intent_crash_boundaries_collisions_and_symlink_rejection`
- `k22_r4_adversarial_tests::test_r4_a03_durable_recovery_250_journals_expiry_protection_cancel_cas_and_quarantine`
- `k22_r4_adversarial_tests::test_r4_a04_linearizable_revocation_publication_fence_barriers_and_no_deadlock`
- `k22_r4_adversarial_tests::test_r4_a05_100_way_concurrent_idempotency_notify_wakeup_conflict_and_restart_unknown`
