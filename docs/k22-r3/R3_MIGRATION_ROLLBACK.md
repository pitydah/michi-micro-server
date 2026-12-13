# K22-R3 Database Migration and Rollback Verification Report (R3-E04, R3-T140)

## 1. Schema Evolution Summary

- **Pre-K22-R3 historical fixture**: `tests/fixtures/historical_v0_2_0.sql` (schema `v29`).
- **Pre-K22-R3 K22-R2 baseline**: schema `v58` (commit `b55573fdd3d596bc917a9433cdda5f85d291c6af`).
- **K22-R3 target**: schema `v59` (Migration 059, additive only; migrations `001..058` untouched).
- **New tables added by Migration 059**:
  - `operation_idempotency_journal`
  - `aircat_push_chunks`
  - `aircat_push_journal`
  - `global_hub_policies`
  - `catalog_meta` (with monotonic `catalog_seq` SQLite triggers on `tracks`)
  - `catalog_albums` (plus indexed `tracks.album_id` backfill)

## 2. Executed Synthetic Lab Results

Raw log: `target/release-evidence/k22-r3/migration_rollback_lab.log`

| Phase | Procedure | Verified Metrics / Checksums | Result |
|---|---|---|---|
| Synthetic Audio Fixture | Generated 1-second 44.1kHz PCM `existing_sample.wav` | `SHA-256: 3fa20276d8a4131431490ed129d0b05fafa4e9c82d4339b5cf635512103d6615` | `CREATED` |
| Phase A (Historical `v29 -> v59`) | Loaded `tests/fixtures/historical_v0_2_0.sql` (`v29`, backup `SHA-256: 936177d80017dab2945d13ae28a5021338bdd5e9023691da1a3a9987bb166c79`), started K22-R3 `michi-server` binary until `/health/live == 200`, stopped cleanly | `_migrations MAX(version) == 59`, `PRAGMA integrity_check == ok`, `PRAGMA foreign_key_check == empty`, all 6 new v59 tables verified present | `PASS` |
| Phase B (`v58 -> v59` with Legacy Grants & Data) | Seeded `v58` DB with synthetic `tracks`, `playlists`, `playlist_tracks`, and legacy `device_access_grants` (`home:legacy-member-1`, `music_control`, `rev=2`); backed up (`SHA-256: 5f97685240b5bffeb9c08886204d027d886e69b2610dc8cd66afed95cf5e69fe`); upgraded via K22-R3 `michi-server` | `_migrations MAX(version) == 59`, `PRAGMA integrity_check == ok`, `PRAGMA foreign_key_check == empty`, legacy `music_control` grant preserved at `rev=2` without escalating to `admin.delegate`, `catalog_albums` backfilled (`1`), playlist `Legacy Playlist` intact | `PASS` |
| Phase C (Rollback Restore) | Removed `-wal`/`-shm` sidecars, restored pre-upgrade `v58` backup | Restored DB `SHA-256: 5f97685240b5bffeb9c08886204d027d886e69b2610dc8cd66afed95cf5e69fe` (exact match), `_migrations MAX(version) == 58`, `PRAGMA integrity_check == ok`, `PRAGMA foreign_key_check == empty` | `PASS` |
| Audio File Immutability | Re-hashed synthetic audio fixture after all upgrade and rollback cycles | `SHA-256: 3fa20276d8a4131431490ed129d0b05fafa4e9c82d4339b5cf635512103d6615` (unchanged) | `PASS` |

## 3. Operational Invariants Confirmed

1. Upgrading from `v29` or `v58` to `v59` is non-destructive and preserves existing tracks, playlists, and explicitly stored grants without privilege escalation.
2. Clean rollback requires stopping the container, discarding `v59` `-wal`/`-shm` files, and restoring the pre-upgrade `v58` SQLite backup before restarting the previous `v58` image.
3. No original audio files are modified or deleted during database migration or rollback.
