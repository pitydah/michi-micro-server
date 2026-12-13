# K22-R4 Database Migration & Rollback Verification (`R4-A06`)

## 1. Additive Schema Evolution (v59 -> v60)

- **Historical Migrations 001–059**: Preserved bit-for-bit untouched (zero destructive edits).
- **Migration 060 (`crates/michi-db/src/r4_hardening.rs`)**:
  - Adds idempotent columns to `aircat_push_journal`: `candidate_rel_path`, `temp_rel_path`, `attempt_seq`, `device_inode`, `quarantine_reason`.
  - Adds index `idx_aircat_push_journal_cursor(phase, session_id)` for cursor-paginated recovery.
  - Adds `VIRTUAL` non-null generated sort columns on `tracks` (`sort_artist`, `sort_album`, `sort_disc`, `sort_track`, `sort_title`) and `catalog_albums` (`sort_title`, `sort_artist`) checked via `pragma_table_xinfo`.
  - Creates composite keyset seek indexes:
    - `idx_tracks_keyset_r4(sort_artist, sort_album, sort_disc, sort_track, sort_title, id)`
    - `idx_tracks_album_keyset_r4(album_id, sort_disc, sort_track, sort_title, id)`
    - `idx_catalog_albums_keyset_r4(sort_title, sort_artist, album_id)`

## 2. Verified `EXPLAIN QUERY PLAN`

- **Tracks keyset seek**: `SEARCH tracks USING INDEX idx_tracks_keyset_r4 ((sort_artist,sort_album,sort_disc,sort_track,sort_title,id)>(?,?,?,?,?,?))` (zero `TEMP B-TREE`, zero `OFFSET`).
- **Albums keyset seek**: `SEARCH catalog_albums USING INDEX idx_catalog_albums_keyset_r4 ((sort_title,sort_artist,album_id)>(?,?,?))` (zero `TEMP B-TREE`, zero `OFFSET`).

## 3. Pre-Upgrade Backup & Rollback Procedure

1. Stop `michi-server` cleanly or trigger `PRAGMA wal_checkpoint(TRUNCATE)`.
2. Copy `michi.db` (and verify SHA-256) to an isolated backup directory before upgrading to v60.
3. Start the K22-R4 binary; verify `SELECT MAX(version) FROM _migrations` returns `60`.
4. To roll back to K22-R3 (v59), stop the K22-R4 binary, restore the pre-upgrade v59 `michi.db` backup, verify SHA-256 match, and start the K22-R3 binary.

## 4. Verification Evidence

- `k22_r4_adversarial_tests::test_r4_a06_migration_v59_to_v60_rollback_and_keyset_query_plan`
- `scripts/qualify_rpi_runtime.py` and `scripts/tests/test_release_gate.py` updated to assert schema version `60`.
