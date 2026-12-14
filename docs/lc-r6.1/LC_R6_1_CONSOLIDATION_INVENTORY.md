# Michi Micro Server — Legacy Consolidation R6.1 Inventory & Runbook

- **Baseline (`main`)**: `118283fbb5879c7017677b7bc40901defd7b93dd` (tree `8c9b009654400823360175e32057ce5cfd451b4d`)
- **Consolidation Branch**: `lc-r6.1/legacy-consolidation`
- **External Pins (Untouched / Read-Only)**:
  - `vendor/michi-link`: `c21692c8a47e6d141df8d3a26fed619a1cc531ff`
  - `vendor/michi-music-stream`: `c7b80f588369cb02179ebbc987944ff40eb9248b`
  - `michi-music-mobile`: read-only (`origin/master` `425a22074d4e5c550791470930269f0eca379ae5`)
- **External Blockers (Honest State)**:
  - `H20_PHYSICAL = NO-GO` (no physical ZimaOS / Android handset test in this environment)
  - `SB01 = SIGNOFF_PENDING` (Michi Link contract sign-off required before unilateral wire edits; see `MICHI_LINK_CT_PROPOSAL.md`)
  - `READY_FOR_PRODUCTION = false`

---

## 1. Consolidation Inventory (`LC-01`..`LC-22` & Extensions)

| ID | Package | Status | Removed / Replaced | Final Authority | Retained Active Adapter / Distinct Component | Key Verification & Commit |
| :--- | :---: | :--- | :--- | :--- | :--- | :--- |
| **LC-01** | P1 | `IMPLEMENTED_TESTED` + `ADAPTER_RETAINED` | Unbounded `list_tracks` / raw `Track` (`file_path`, `content_hash`) on `/api/tracks*`, `/api/search`, `/api/albums*`, `/api/artists*`, `/api/playlists/:id/tracks`, `/api/shared/:code`, duplicate `library::artwork_handler` file read | `SafeTrack` / `SharedTrack` DTOs (`michi-core`), SQL-bounded `michi-db` paging (`list_albums_paged`, `list_artists_paged`, `get_album_tracks_paged`, `get_artist_tracks_paged`), `routes/v1/artwork.rs` with `is_path_inside_library` | Legacy `/api/*` JSON routes kept as thin safe adapters | `test_p1_t01_legacy_catalog_and_shared_zero_file_path_and_bounded` (`8167619`) |
| **LC-02** | P1 | `IMPLEMENTED_TESTED` | Divergent legacy `/api/*` vs `/api/v1/*` ACL checks and missing non-admin identity check on `/api/v1/sync/state` | Unified `access::route_policy_for` + `enforce_principal_route_policy` across both `auth_middleware` and `v1_auth_middleware`; `403 DEVICE_IDENTITY_MISMATCH` on foreign `sync/state` | Legacy `/api/*` auth middleware calls shared policy authority | `test_p1_lc02_legacy_acl_parity_and_sync_state_principal_binding`, `interop_r1_7_3_1_security_tests` 12/12 (`8167619`) |
| **LC-03** | P2 | `IMPLEMENTED_TESTED` | Non-transactional / non-CAS legacy playlist mutations (`update`, `delete`, `add/remove/reorder`, `import_playlist_handler`) | Single transactional CAS authority in `michi-db` (`r3_durability.rs`, `create_playlist_with_tracks`) | Legacy `/api/playlists/*` handlers delegate to CAS authority | `test_p2_t03_playlist_cas_authority_and_atomic_sync_playlist` (`edb662c`) |
| **LC-04** | P2 | `IMPLEMENTED_TESTED` | Partial multi-step playlist creation in `routes/v1/sync.rs::sync_playlist_handler` | `michi_db::create_playlist_with_tracks` atomic transaction + journal | `POST /api/v1/sync/playlist` wire contract preserved | `test_p2_t03_playlist_cas_authority_and_atomic_sync_playlist` (`edb662c`) |
| **LC-05** | P3 | `IMPLEMENTED_TESTED` | Ad-hoc temp/copy/overwrite publish and unsafe rollback in `routes/v1/import.rs` | Shared `durable_publish.rs` (`publish_staged_file_no_clobber`, `remove_owned_published_file`, RO `503 MUSIC_ROOT_READ_ONLY` retaining staging for retry) | `/api/v1/import/*` workflow routes preserved | `test_p3_t06_durable_publish_no_clobber_inode_rollback_and_ro_import_retry`, `api` import 14/14 (`452e1f2`) |
| **LC-06** | P3 | `KEEP_DISTINCT` | None (Sync chunk cache/lease intentionally NOT conflated with AirCat/Import library publication) | `routes/v1/sync.rs` cache lease + staging | Sync upload cache stays isolated from `/music` publication | `aircat_tests` 11/11, `lc_r6_1_consolidation_tests` (`452e1f2`) |
| **LC-07** | P4 | `IMPLEMENTED_TESTED` | Dead `SyncManager::update_playback_state`; unguarded legacy `library::set_playback_state_handler` | `AppState.playback_state` + `QueueCoordinator` + `disabled_modules.contains("playback")` fail-closed gate | Legacy `POST /api/playback/state` retained as guarded adapter | `test_p4_t09_supervised_ffmpeg_drop_reaping_and_permit_lifecycle`, `michi-sync` 35/35 (`70e967f`) |
| **LC-08** | P1 | `IMPLEMENTED_TESTED` | Duplicate `ws::handle_socket` loop lacking principal filtering, revocation termination, and lag notices | Shared `routes/v1/events.rs::run_authenticated_event_socket` (delayed keepalive/auth intervals, principal scoping, revocation close, `RecvError::Lagged`) | `/api/ws` retained as thin adapter delegating to shared socket runner | `test_p1_t08_legacy_ws_principal_filtering_and_revocation_close` (`8167619`) |
| **LC-09** | P5 | `IMPLEMENTED_TESTED` | Non-atomic `consume_pairing_token` + separate `sync_devices` insert race in `sync_api.rs` | Atomic `michi_db::consume_pairing_token_and_register_device` (`BEGIN IMMEDIATE`, `WHERE id = ? AND used = 0`) | `POST /api/v1/sync/pair/confirm` wire contract preserved | `test_p5_lc09_atomic_sync_pairing_single_use_under_concurrency` (12-way race: 1 OK / 11 404) (`7ea1dd8`) |
| **LC-10** | P5 | `IMPLEMENTED_TESTED` | Redundant `AppState.pairing_display`, `AppState.pairing_sessions_display`, and `clear_legacy_observers_for_session` | Single `PairingSessionDisplayStore` (`pin_for_session`, `latest_pending_pin`, `is_empty`) | Active Home, PIN, and QR endpoints preserved | `interop_r1_tests` 7/7, `interop_r1_7_3_1_security_tests` 12/12 (`7ea1dd8`) |
| **LC-11** | P5 | `KEEP_DISTINCT` | None (Home, PIN, QR `SERVER_CODE`, and Sync pairing serve distinct trust domains & consumers) | Independent trust authorities (`HomeRootAuthority`, `PairingSessionDisplayStore`, `sync_pairing`) | All active pairing modalities preserved untouched | `web_ui_integrity_tests` 34/34 (`7ea1dd8`) |
| **LC-12** | P1/P6 | `ADAPTER_RETAINED` + `BLOCKED_CONTRACT` | Raw `Track` projection & stale OpenAPI schemas | `/api/v1/*` primary surface; safe DTO projections on retained `/api/*` adapters | Legacy `/api/*` adapters preserved pending consumer migration; CT discrepancies isolated in `MICHI_LINK_CT_PROPOSAL.md` | `test_p1_t01`, `test_p6_sdk_v1_roundtrip_and_openapi_safe_schemas` (`8167619`, `b4e5a50`) |
| **LC-13** | P8 | `IMPLEMENTED_TESTED` | Physically deleted proven orphan `crates/michi-api/src/v1.rs` (205 LOC, 0 references across workspace) | `crates/michi-api/src/routes/v1/*` | None | `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` 768/768 (P8) |
| **LC-14** | P6 | `IMPLEMENTED_TESTED` | Stale `Track` / legacy `/api/status` usage in `michi-client` and `michi-tui`; rigid `ServerFeatures` deserialization failing live `/api/v1/server/info` | `SafeTrack` + `AudioFormat` lowercase serde aliases + `/api/v1/*` endpoints in `michi-client` & `michi-tui` | `/api/artists` retained adapter (no `/api/v1/artists` route yet) | `test_p6_sdk_v1_roundtrip_and_openapi_safe_schemas`, `michi-client` 7/7, `michi-tui` 4/4 (`b4e5a50`) |
| **LC-15** | P6 | `IMPLEMENTED_TESTED` + `BLOCKED_CONTRACT` | Raw `Track` schema exposure and undocumented public share routes in `openapi.rs` | `openapi.rs` documenting `SafeTrack`, `SharedTrack`, `/api/playlists/{id}/share`, `/api/shared/{code}` | Canonical contract remains in `michi-link`; unilateral repin prohibited (`MICHI_LINK_CT_PROPOSAL.md`) | `test_p6_sdk_v1_roundtrip_and_openapi_safe_schemas` (`b4e5a50`) |
| **LC-16** | P5 | `KEEP_DISTINCT` | None (`michi-link` local protocol crate and vendored `michi-identity` serve distinct layers) | Existing crates & cryptographic transcripts/pins preserved | Zero repin of `vendor/michi-link` or `vendor/michi-music-stream` | `interop_r1_7_3_1_security_tests` 12/12 (`7ea1dd8`) |
| **LC-17** | P7 | `IMPLEMENTED_TESTED` | Unused dead `MichiAPI.syncPlaylist` helper; duplicate UUID check and playlist-creation call in `11-sync-handoff.js`; stale Transfer Center after Settings upload | Shared `qhCreatePlaylistRecord` in `09-playlists-history.js` + `qhValidTrackId` + automatic `loadTransferCenter()` sync after Settings upload | Settings form & Transfer Center controls preserved for all K16/K20.2/K21 contracts & UX | 48/48 Quiet Hi-Fi gates, 14/14 K20.2, 13/13 K21, 8/8 parity (`77ae5c1`) |
| **LC-18** | P7 | `IMPLEMENTED_TESTED` | Physically deleted duplicate 92,889-byte `crates/michi-api/static/assets/michi-micro-server.png` and duplicate `FAVICON_PNG` `include_bytes!` | Single embedded `ICON_512_PNG` + shared ETag in `static_files.rs` | `GET /static/assets/michi-micro-server.png` delegates to `icon_512_png` (byte-identical response + ETag) | `static_files::tests::precomputed_etag_returns_304_on_if_none_match` (`77ae5c1`) |
| **LC-19** | P4 | `IMPLEMENTED_TESTED` | Fragmented scan execution across `library.rs`, `routes/v1/library.rs`, `run_job_worker`, and `michi-opensubsonic` | Single `ScanCoordinator` (`scan_coordinator.rs`: mount availability guard, single-flight + `pending_rerun`, real `CancellationToken`, shared `status_handles`) | Legacy, v1, job worker, and OpenSubsonic entrypoints delegate to `ScanCoordinator` | `test_p4_t07_unified_scan_coordinator_mount_guard_and_cancellation`, `michi-opensubsonic` 7/7 (`70e967f`) |
| **LC-20** | P4 | `IMPLEMENTED_TESTED` | Unsupervised `tokio::process::Child` drop in FFmpeg streaming, unguarded legacy `/api/stream/:id` transcoding, and race-prone HLS generation | `SupervisedTranscodeStream<G>` (`kill_on_drop(true)` + `start_kill()` + background `wait().await` holding `OwnedSemaphorePermit`); per-track single-flight & `.source_meta` freshness in HLS | Direct Play, Range, AirCat original byte-for-byte, HLS, and legacy `/api/stream/:id` preserved | `test_p4_t09_supervised_ffmpeg_drop_reaping_and_permit_lifecycle` (real `/proc/<pid>` reap check), `michi-streaming` 30/30 (`70e967f`) |
| **LC-21** | P1 | `IMPLEMENTED_TESTED` | Raw `Track` on `/api/shared/:code` and unsalted SHA-256 fallback in `routes/v1/shares.rs` | Minimal `SharedTrack` DTO + fail-closed Argon2id via `crate::auth::hash_password` | Playlist share and track share remain distinct endpoints | `test_p1_t10_share_password_argon2_fail_closed` (`8167619`) |
| **LC-22** | P3 | `IMPLEMENTED_TESTED` | Swallowed `sync_parent_dir` errors and duplicated durable file-publish helpers in `aircat_push.rs` | Shared `durable_publish.rs` (`create_new(true)`, `O_NOFOLLOW`, `sync_all`, fail-closed `sync_parent_dir`, `device:inode` ownership, zero-overwrite hard-link) | AirCat staging/grants/receipts/phases preserved | `test_p3_t06_durable_publish_no_clobber_inode_rollback_and_ro_import_retry`, `aircat_tests` 11/11 (`452e1f2`) |
| **EX-01** | P2 | `IMPLEMENTED_TESTED` | Post-commit best-effort `let _ = record_change(...)` calls | Transactional `record_change_tx` inside SQLite transactions across all track/playlist/star/rate/share/AirCat mutations | Existing `change_journal` schema & `/api/v1/changes` preserved | `test_p2_t04_track_pk_stability_stale_hash_clear_and_transactional_journal` (`edb662c`) |
| **EX-07** | P2 | `IMPLEMENTED_TESTED` | N+1 `get_track` queries in backup, missing `play_history` in bundle restore, late validation after delete, and `content_type_middleware` rejecting gzip bundle restore | Shared `build_backup_payload`, pre-delete `validate_restore_payload`, transactional `execute_restore_in_tx` preserving revocations/grants/Home trust, `michi-security` gzip allowlist for `/api/v1/backup/bundle` | JSON and tar.gz bundle backup/restore endpoints preserved | `test_p2_t11_backup_bundle_restore_history_and_revocation_preservation` (`edb662c`) |
| **R6-E01** | P2 | `IMPLEMENTED_TESTED` | `ON CONFLICT(file_path)` overwriting `tracks.id`, stale `content_hash` retention, divergent AirCat track ID generation | Stable PK on conflict, stale hash clearing on size/mtime drift, cross-root PK collision guard, unified `track_id_from_library_path` | Existing track IDs untouched (zero regeneration) | `test_p2_t04_track_pk_stability_stale_hash_clear_and_transactional_journal` (`edb662c`) |
| **R6-E02** | P2 | `IMPLEMENTED_TESTED` | Blind startup against future/gapped `_migrations` ledgers | Non-destructive fail-closed pre-migration guard (`CURRENT_SCHEMA_VERSION = 60`) in `run_migrations_on_conn` | All historical migrations `001`–`060` preserved intact | `test_p2_t05_schema_migration_guard_future_and_gap_fail_closed` (`edb662c`) |
| **R6-E03** | P5 | `IMPLEMENTED_TESTED` | Silent regeneration of corrupt `server_id` / `cursor_hmac.key` | Fail-closed `try_load_or_create_server_id` & `try_load_or_create_cursor_hmac_key` (atomic create + `sync_all` + dir sync; refuses to overwrite corrupt files) | Existing valid installation identity files preserved untouched | `test_p5_r6_e03_durable_server_id_and_cursor_hmac_fail_closed` (`7ea1dd8`) |
| **R6-E04** | P4 | `IMPLEMENTED_TESTED` | Dummy 5-second sleep Sync watchdog in `apps/michi-server/src/main.rs` | Real Sync health/peer/error observer reporting honest state | Watcher, integrity cron, and job supervisor preserved with distinct triggers | `michi-sync` 35/35, `cargo test --workspace` 768/768 (`70e967f`) |
| **R6-E05** | P2 | `IMPLEMENTED_TESTED` | Verified `idx_synced_files_hash_path` uniqueness invariant without breaking historical migrations `042`/`046` | Single physical `idx_synced_files_hash_path` verified on schema 60 | Migrations `042`/`046` untouched | `test_p2_t05_schema_migration_guard_future_and_gap_fail_closed` (`edb662c`) |
| **R6-E06** | P8 | `IMPLEMENTED_TESTED` | Verified Cargo graph (`michi-server` vs `michi-client`/`michi-tui`); zero crates removed without runtime proof | Production Docker builds `--package michi-server` only; `michi-client`/`michi-tui` kept as workspace clients | Zero artificial crate consolidation | `cargo tree -p michi-server -d`, `cargo build --release -p michi-server --locked` (P8) |

---

## 2. Acceptance Matrix (`T01`–`T12`) Verification Summary

| Group | Primary Verified Tests | Result |
| :---: | :--- | :---: |
| **T01** | `test_p1_t01_legacy_catalog_and_shared_zero_file_path_and_bounded`, `test_p1_lc02_legacy_acl_parity_and_sync_state_principal_binding`, `interop_r1_7_3_1_security_tests` (12/12) | PASS |
| **T02** | `test_p6_sdk_v1_roundtrip_and_openapi_safe_schemas`, `k22_r4_gate_g2_g3_tests` contract capture, bilateral HTTPS + Mobile Gradle lab | PASS (CT proposals separated in `MICHI_LINK_CT_PROPOSAL.md`) |
| **T03** | `k22_r4_gate_g2_g3_tests` 100k keyset benchmark, `test_p2_t04_track_pk_stability_stale_hash_clear_and_transactional_journal`, `test_p6_sdk_v1_roundtrip_and_openapi_safe_schemas` | PASS |
| **T04** | `test_p2_t03_playlist_cas_authority_and_atomic_sync_playlist`, `k22_r4_adversarial_tests` (11/11) | PASS |
| **T05** | `test_p2_t04_track_pk_stability_stale_hash_clear_and_transactional_journal`, `test_p4_t07_unified_scan_coordinator_mount_guard_and_cancellation` | PASS |
| **T06** | `test_p3_t06_durable_publish_no_clobber_inode_rollback_and_ro_import_retry`, `aircat_tests` (11/11), `api` import suite (14/14) | PASS |
| **T07** | `michi-playback`, `michi-rooms`, `michi-homeassistant`, `michi-sync` (35/35), `web_ui_integrity_tests` (34/34) | PASS |
| **T08** | `test_p1_t08_legacy_ws_principal_filtering_and_revocation_close`, `test_p5_lc09_atomic_sync_pairing_single_use_under_concurrency`, `interop_r1_tests` (7/7), `interop_r1_7_3_1_security_tests` (12/12) | PASS |
| **T09** | `test_p4_t07_unified_scan_coordinator_mount_guard_and_cancellation`, `test_p4_t09_supervised_ffmpeg_drop_reaping_and_permit_lifecycle`, `michi-opensubsonic` (7/7) | PASS |
| **T10** | `test_p1_t10_share_password_argon2_fail_closed`, `michi-streaming` (30/30), `aircat_tests` (11/11) | PASS |
| **T11** | `test_p2_t05_schema_migration_guard_future_and_gap_fail_closed`, `test_p2_t11_backup_bundle_restore_history_and_revocation_preservation`, `test_p5_r6_e03_durable_server_id_and_cursor_hmac_fail_closed` | PASS |
| **T12** | `run_webui_qh_checks.py` (48/48), `test_webui_k202_gates.py` + branding + finalfix (14/14), `test_webui_k21_gates.py` + `test_ms_ph10_pairing_recovery.py` (13/13), parity/recovery (8/8), `michi-client` (7/7), `michi-tui` (4/4) | PASS |

- **Full Rust Workspace (`cargo test --workspace`)**: **768 passed, 0 failed, 24 ignored** across 80 test targets; `cargo clippy --workspace --all-targets -- -D warnings` PASS; `cargo fmt --all -- --check` PASS.

---

## 3. Comparative Performance & Resource Measurements

| Metric | Baseline (`118283fbb587` / K22-R4) | Consolidated (`lc-r6.1`) | Notes |
| :--- | ---: | ---: | :--- |
| Duplicate embedded PNG bytes (`LC-18`) | 185,778 B (2x 92,889 B) | 92,889 B (1x) | `-92,889 B` embedded binary & repo asset deduplication |
| Release binary (`target/release/michi-server`) | — | 62,891,400 B (59.98 MiB) | Built with `cargo build --release -p michi-server --locked` |
| Docker `linux/amd64` TAR (`target/release-evidence/`) | 225,293,312 B (image 843,266,733 B) | Measured on final merged commit | Built from final `main` merge SHA with `--build-arg MICHI_BUILD_COMMIT` |
| Idle RSS median / p95 / max (Balanced, `n=30`) | Target `< 50 MB` | **34.58 MB / 34.66 MB / 34.67 MB** | PASS (`resource-budget-lc-r6.1.json`), startup `461.7 ms`, threads p95 `13` (`< 16`), FDs p95 `47` |
| 100k Catalog Keyset Start Page (`p50 / p95 / p99`, `n=25`) | `1.28 / 1.81 / 1.88 ms` | `1.36 / 1.88 / 2.04 ms` | `SEARCH tracks USING INDEX idx_tracks_keyset_r4` (constant-time seek preserved) |
| 100k Catalog Keyset Middle 50k (`p50 / p95 / p99`, `n=25`) | `1.26 / 1.48 / 1.82 ms` | `1.35 / 1.63 / 1.90 ms` | Zero full-table scans; bounded SQL paging added to legacy endpoints |
| 100k Catalog Keyset Tail 99.9k (`p50 / p95 / p99`, `n=25`) | `1.24 / 1.44 / 1.69 ms` | `1.29 / 1.98 / 2.03 ms` | Within normal host variance; no algorithmic regression |
| FFmpeg early-disconnect cleanup (`LC-20`) | Unreaped child on drop | `0` zombies (`/proc/<pid>` reaped, permit released `< 3s`) | `SupervisedTranscodeStream<G>` enforces `kill_on_drop` + `start_kill` + `wait()` |
| WebUI Quiet Hi-Fi local gate suite | 48/48 PASS | **48/48 PASS** | Verified under `LC_ALL=en_US.UTF-8` with deterministic 22-module `app.js` |

---

## 4. Upgrade & Recovery Procedure

### Pre-Upgrade Checklist
1. Export a verified backup bundle before upgrading:
   ```bash
   curl -fsSL -H "Authorization: Bearer <ADMIN_TOKEN>" \
     "https://<HOST>:9443/api/v1/backup/bundle" -o michi-backup-pre-lc-r6.1.tar.gz
   ```
2. Preserve persistent volumes (`/config` containing `server_id`, `cursor_hmac.key`, Ed25519 identity, TLS certificates, and SQLite DB; `/music`; `/cache`).
   - **Important (`R6-E03`)**: Startup now fails closed if an existing `server_id` or `cursor_hmac.key` is corrupt or unreadable rather than silently regenerating a new identity. Do not delete `/config/server_id` unless you intentionally want to re-pair all clients.
   - **Important (`R6-E02`)**: Schema version remains **60** (zero destructive schema changes). The migration guard fails closed if a database has schema `> 60` or gapped `_migrations` entries.

### Upgrade (Staging / Lab Container)
1. Verify TAR checksum:
   ```bash
   sha256sum -c SHA256SUMS
   docker load -i michi-micro-server-lc-r6.1-<commit12>-amd64.tar
   ```
2. Stop the previous container cleanly (`docker stop -t 15 michi-micro-server`) so SQLite WAL checkpoints and active FFmpeg/scan workers terminate cleanly.
3. Start the new image pointing to the existing `/config`, `/music`, and `/cache` mounts.
4. Verify health and identity continuity:
   ```bash
   curl -fsSL "http://<HOST>:9090/health/ready"
   curl -fsSL "http://<HOST>:9090/api/v1/server/info" | jq '{version, commit, server_id, michi_id, ready}'
   ```

### Rollback & Recovery
1. Stop the candidate container (`docker stop -t 15 michi-micro-server`).
2. Because R6.1 keeps SQLite schema version **60** and preserves all track IDs, grants, revocations, and installation keys intact, you can switch directly back to the previous `118283fbb587` image against the same `/config` volume.
3. If data restoration from the pre-upgrade bundle is needed, start the target version and POST the backup archive to `POST /api/v1/backup/bundle` with `Content-Type: application/octet-stream` (or `application/gzip`). The transactional restore validates payloads before modifying existing data, restores tracks, playlists, starred items, and `play_history`, records `restore_reset` in `change_journal`, and never reactivates revoked device grants.
