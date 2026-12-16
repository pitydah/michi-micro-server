# Michi Micro Server — Legacy Consolidation R6.1 Terminal Convergence Inventory & Runbook

- **Pre-PR #39 Baseline (`main`)**: `118283fbb5879c7017677b7bc40901defd7b93dd` (tree `8c9b009654400823360175e32057ce5cfd451b4d`)
- **Audited Post-PR #39 `main` Baseline**: `74fdf91cd8d4b8b2838907237657f94d8fe6a330` (tree `e406f7136bea2f1eb37312c609efccbbc2811ba2`)
- **Terminal Convergence Branch**: `lc-r6.1/terminal-convergence`
- **SQLite Schema Version**: **`61`** (single additive `migration_061` over historical `001`–`060`: `change_journal.seq`, `change_journal_meta`, `import_file_journal`)
- **External Pins (Strictly Frozen / Read-Only — Untouched)**:
  - `vendor/michi-link`: `c21692c8a47e6d141df8d3a26fed619a1cc531ff`
  - `vendor/michi-music-stream`: `c7b80f588369cb02179ebbc987944ff40eb9248b`
  - `michi-music-mobile`: read-only (`origin/master` `425a22074d4e5c550791470930269f0eca379ae5`; local `master` `ae66a4f854d22ea62cb9dab92612fbdd0e5c0852`)
- **External Blockers (Honest State — Not Hidden)**:
  - `H20_PHYSICAL = NO-GO` (no physical ZimaOS host or physical Android handset attached in this environment)
  - `SB01 = SIGNOFF_PENDING` (joint sign-off required before emitting `features.pair_start_v1` or retiring `SERVER_CODE`; see `MICHI_LINK_CT_PROPOSAL.md`)
  - `READY_FOR_PRODUCTION = false` (internal consolidation lane closed; full product remains `PARTIAL_WITH_EXTERNAL_BLOCKERS`)

---

## 1. Terminal Convergence Deficiency Closure (`LC-DEF-01` .. `LC-DEF-08`)

| Deficiency | Package & Commit | Displaced / Deleted Code & Migrated Callers | Final Single Authority | Discriminating Verification | Status |
| :---: | :---: | :--- | :--- | :--- | :---: |
| **LC-DEF-01** | **TC01** (`802647f`) | Added `resources.playlists` allowlist + live DB ACL revalidation + `PublicationFence` barrier across all legacy/v1/sync playlist mutations; replaced raw filesystem `file_path` in non-admin M3U export with `/api/v1/stream/{id}`; replaced unbounded `list_tracks` in OpenSubsonic `getRandomSongs` with SQL-bounded query and propagated write errors; added fail-closed SSE playlist filtering | `routes/v1/playlists.rs::authorize_playlist_mutation`, `michi_db::create_playlist_with_tracks` (atomic batch `POST /api/v1/playlists { track_ids }`) | `test_tc01_playlist_allowlist_revocation_atomic_batch_m3u_and_sse_isolation` | `IMPLEMENTED_TESTED` |
| **LC-DEF-02** | **TC02** (`47b076d`) | Replaced fatal cross-root PK collision error with non-destructive distinct UUID allocation (`upsert_track_tx_returning_id`, `index_published_aircat_track_atomic`); eliminated full-library RAM scans on `/api/v1/sync/manifest` & `/delta`; replaced SQL `OFFSET` pagination on `/api/v1/search` with true 6-column keyset seek; added `migration_061` (`change_journal.seq`, `change_journal_meta`, `import_file_journal`) and monotonic `read_journal_delta_since` (`Continuation`/`NoMore`/`ResetRequired`) | `michi_db::upsert_track_tx_returning_id`, `michi_db::read_journal_delta_since`, `michi_db::get_tracks_manifest_paged`, `michi_db::search_tracks_keyset_snapshot` | `test_tc02_cross_root_pk_collision_durable_journal_seq_and_search_keyset`, `michi-db` (21/21) | `IMPLEMENTED_TESTED` |
| **LC-DEF-03** | **TC03** (`42c1c09`) | Hardened `remove_owned_published_file` with typed `RemoveOwnedOutcome` refusing `None`, mismatched `device:inode`, and symlinks; replaced ad-hoc temp publish/unlink with two-phase `prepare_temp_for_publish` (UUID nonce + `create_new(true)` + `O_NOFOLLOW`) + `finalize_prepared_publish`; persisted `import_file_journal` intent (`owned_device_inode`) BEFORE `hard_link`; added `BEGIN IMMEDIATE` CAS session claim, atomic multi-track commit returning exact DB PKs, foreign-file reuse protection, and startup `recover_import_journal_sessions` | `durable_publish.rs` + `michi_db` `import_file_journal` + `routes/v1/import.rs::recover_import_journal_sessions` | `test_tc03_import_durable_journal_cas_ownership_guard_and_startup_recovery`, `api` import (16/16) | `IMPLEMENTED_TESTED` |
| **LC-DEF-04** | **TC04** (`6f19b95`) | Replaced manual `backup.rs` track mapping with shared `michi_db::list_tracks_tx`; upgraded single-read-tx export with additive playlist identity/entry fields (`id`, `owner_user_id`, `version`, `share_code`, `is_public`, `entries: Vec<BackupPlaylistEntry>`) while preserving `version: 1` JSON wire compat and `version: 2` tar.gz bundle; rewrote `execute_restore_in_tx` to preserve exact `playlist_id`/`entry_id`/`position`/duplicates, monotonic `version`, strict `play_history` FK insert, `restore_mode` classification, non-reactivation of revoked shares/grants/Home revocations, and `restore_reset` journal marker | `routes/v1/backup.rs::build_backup_payload` + `execute_restore_in_tx` | `test_tc04_backup_restore_preserves_playlist_ids_entries_duplicates_and_revocations`, `api` backup (1/1) | `IMPLEMENTED_TESTED` |
| **LC-DEF-05** | **TC05** (`f7f7811`) | **Deleted** 79 lines of silent `let _ =` playback bypasses in `library.rs::set_playback_state_handler` and **deleted** direct `engine.pause/resume/stop/next/previous/set_volume` calls in `crates/michi-homeassistant/src/lib.rs::handle_command`; migrated legacy `/api/playback/state`, Home Assistant MQTT (`AppStateHaCommander`), `rooms.rs::play_room_handler`, `announce.rs::announce_handler`, and `modules.rs` onto unified command authority | `crates/michi-api/src/playback_authority.rs::execute_playback_command` + `HaPlaybackCommander` trait | `test_tc05_unified_playback_authority_legacy_ha_and_rooms_fail_closed`, `michi-homeassistant` (7/7), `michi-playback` (22/22), `michi-rooms` (14/14) | `IMPLEMENTED_TESTED` |
| **LC-DEF-06** | **TC06** (`d22c096`) | **Deleted** duplicate `tokio::spawn` scanner loop in `crates/michi-opensubsonic/src/routes.rs`; replaced racy `Mutex`/`Notify` in `ScanCoordinator` with race-free `tokio::sync::watch` generation-tracked coalescing + RAII `ActiveScanGuard` Drop; migrated all 6 scan inputs (legacy `/api/scan`, v1 `/api/v1/library/scan`, job worker, OpenSubsonic `startScan`, daily integrity cron, watcher re-enable); eliminated double file open in OpenSubsonic `stream`/`download`; wired honest `SyncPeerHealth` watchdog replacing `sync_tx.receiver_count()` | `crates/michi-api/src/scan_coordinator.rs::ScanCoordinator` (`AppStateScanTrigger`), `SyncPeerHealth` | `test_tc06_all_scan_inputs_coalesced_watch_guard_and_honest_sync_peer_health`, `michi-opensubsonic` (8/8), `michi-scanner` (17/17), `michi-streaming` (30/30) | `IMPLEMENTED_TESTED` |
| **LC-DEF-07** | **TC07** (`6cd50c2`) | **Deleted** duplicate playlist-creation form (`#sync-playlist-name`, `#qh-local-playlist-create`, `#sync-playlist-result`) and duplicate file-upload staging UI from Settings `#stab-library`; consolidated playlist creation into single `#qh-playlist-editor` (using atomic `POST /api/v1/playlists { track_ids }`) and file upload staging into `#qh-transfer-center-panel`; replaced Settings slots with clean contextual shortcuts (`#qh-settings-open-playlists`, `#qh-settings-open-transfers`) keeping 0 DAG cycles & 0 extra module edges | `#qh-playlist-editor` (`09-playlists-history.js`), `#qh-transfer-center-panel` (`11-sync-handoff.js`), cross-view routing in `15-startup-actions.js` | `run_webui_qh_checks.py` (**48/48 PASS**), `audit_webui_qh_dependencies.cjs --check`, `check_i18n_parity.py` (9 locales, 927 keys), `check_webui_action_contracts.py` (94/94 actions) | `IMPLEMENTED_TESTED` |
| **LC-DEF-08** | **TC08–TC10** (`a7d7f20`, `b0ac07c`, TC10) | Hardened `try_load_or_create_server_id` to fail closed if `server_id` is missing when server-generated post-boot identity/key markers (`cursor_hmac.key`, `receiver_credentials.key`, `identity.key`, `michi_identity.json`, `home_root.json`, `home_identity.json`) exist (preserving pre-provisioned first boots and legacy `v0.2.0` DB-only upgrades); restored original R6.1 `CT-01`..`CT-04` numbering and separated `SB01` in `MICHI_LINK_CT_PROPOSAL.md`; audited `synced_files` indexes (`R6-E05`) and Cargo dependency graph (`R6-E06`); updated upgrade/rollback runbook for schema `60 -> 61`; verified full workspace, CI, patches, and `linux/amd64` Docker TAR | `michi-config::try_load_or_create_server_id`, `docs/lc-r6.1/MICHI_LINK_CT_PROPOSAL.md`, `docs/lc-r6.1/LC_R6_1_CONSOLIDATION_INVENTORY.md` | `test_tc08_server_id_missing_in_existing_install_fails_closed_and_schema_audit`, `lc_r6_1_consolidation_tests` (21/21), full workspace (777/777) | `IMPLEMENTED_TESTED` (wire CT & H20 remain `BLOCKED_CONTRACT` / `BLOCKED_DEVICE`) |

---

## 2. Full Crosswalk (`LC-01`..`LC-22`, `EX-01/07`, `R6-E01`..`R6-E07`)

| ID | Status | Displaced / Deleted | Final Authority | Retained Adapter / Distinct Component | Key Verification |
| :--- | :--- | :--- | :--- | :--- | :--- |
| **LC-01** | `IMPLEMENTED_TESTED` + `ADAPTER_RETAINED` | Unbounded `list_tracks`, raw `Track` (`file_path`) on legacy/shared/M3U/OpenSubsonic | `SafeTrack`/`SharedTrack`, SQL-bounded `michi-db`, `/api/v1/stream/{id}` M3U | Legacy `/api/*` & `/api/artists*` bounded adapters | `test_p1_t01`, `test_tc01`, `test_tc02` |
| **LC-02** | `IMPLEMENTED_TESTED` | Divergent legacy/v1 ACL checks, missing playlist resource allowlists & live revocation barrier | `access::route_policy_for`, `enforce_principal_route_policy`, `authorize_playlist_mutation` + `PublicationFence`, `403 DEVICE_IDENTITY_MISMATCH` | Legacy auth middleware delegates to shared authority | `test_p1_lc02`, `test_tc01`, `interop_r1_7_3_1_security_tests` (12/12) |
| **LC-03** | `IMPLEMENTED_TESTED` | Non-transactional / non-CAS legacy playlist mutations & ID-losing restore | `michi-db` transactional CAS (`r3_durability.rs`), identity-preserving `execute_restore_in_tx` | Legacy `/api/playlists/*` delegate to CAS authority | `test_p2_t03`, `test_tc01`, `test_tc04` |
| **LC-04** | `IMPLEMENTED_TESTED` | Partial multi-step playlist creation in `sync_playlist_handler` & WebUI N+1 adds | Atomic `create_playlist_with_tracks` on `POST /api/v1/playlists { track_ids }` & `POST /api/v1/sync/playlist` | Both wire contracts preserved | `test_p2_t03`, `test_tc01`, WebUI 48/48 |
| **LC-05** | `IMPLEMENTED_TESTED` | Ad-hoc temp/copy publish, unsafe rollback, non-durable Import crash recovery | `durable_publish.rs` two-phase publish + `import_file_journal` + CAS commit + startup `recover_import_journal_sessions` | `/api/v1/import/*` routes preserved | `test_p3_t06`, `test_tc03`, `api` import (16/16) |
| **LC-06** | `KEEP_DISTINCT` | None (Sync chunk cache intentionally separated from AirCat/Import library publication) | Shared `durable_publish.rs` primitives; distinct Sync cache lease vs Import vs AirCat | Sync cache never writes into `/music` | `aircat_tests` (11/11), `test_tc03` |
| **LC-07** | `IMPLEMENTED_TESTED` | Dead `SyncManager::update_playback_state`; 79-LOC legacy bypass; direct HA `engine.*` calls | `playback_authority.rs::execute_playback_command` + `AppStateHaCommander` | Legacy `POST /api/playback/state`, HA MQTT, Rooms, Announce all delegate to single authority | `test_tc05`, `michi-homeassistant` (7/7), `michi-playback` (22/22) |
| **LC-08** | `IMPLEMENTED_TESTED` | Duplicate `ws::handle_socket` loop; unfiltered playlist SSE events | Shared `run_authenticated_event_socket` + fail-closed SSE playlist allowlist filter | `/api/ws` and `/api/v1/events` remain distinct transports over shared filtering/revoke/lag logic | `test_p1_t08`, `test_tc01` |
| **LC-09** | `IMPLEMENTED_TESTED` | Non-atomic pairing token consume + register race | `michi_db::consume_pairing_token_and_register_device` (`BEGIN IMMEDIATE`, single-use) | `POST /api/v1/sync/pair/confirm` preserved | `test_p5_lc09` (12-way race: 1 OK / 11 404) |
| **LC-10** | `IMPLEMENTED_TESTED` | Deleted `pairing_display`, `pairing_sessions_display`, `clear_legacy_observers_for_session` | Single `PairingSessionDisplayStore` | Home/PIN/QR endpoints preserved | `interop_r1_tests` (7/7), `interop_r1_7_3_1_security_tests` (12/12) |
| **LC-11** | `KEEP_DISTINCT` | None | Independent trust authorities (Home, PIN, QR `SERVER_CODE`, Sync) | Active pairing modalities preserved (`SB01 = SIGNOFF_PENDING`) | `web_ui_integrity_tests` (34/34), Mobile Gradle lab |
| **LC-12** | `ADAPTER_RETAINED` + `BLOCKED_CONTRACT` | Raw `Track` projection & stale OpenAPI schemas | `/api/v1/*` primary surface + safe bounded `/api/*` adapters | No unilateral public route removal; CT tracked in `MICHI_LINK_CT_PROPOSAL.md` | `test_p1_t01`, `test_p6_sdk_v1_roundtrip_and_openapi_safe_schemas` |
| **LC-13** | `IMPLEMENTED_TESTED` | Deleted orphan `crates/michi-api/src/v1.rs` (205 LOC, 0 refs) | `crates/michi-api/src/routes/v1/*` | None | `cargo clippy --workspace --all-targets --locked -- -D warnings` |
| **LC-14** | `IMPLEMENTED_TESTED` | Stale `Track`/status usage & rigid `ServerFeatures` in `michi-client`/`michi-tui` | `SafeTrack` + `/api/v1/*` in SDK/TUI | `/api/artists` adapter retained until `/api/v1/artists` ratified (`CT-04`) | `michi-client` (7/7), `michi-tui` (4/4), `test_p6` |
| **LC-15** | `IMPLEMENTED_TESTED` + `BLOCKED_CONTRACT` | Raw `Track` in `openapi.rs` | Safe `openapi.rs` matching observed runtime | Normative contract stays frozen in `vendor/michi-link` | `test_p6_sdk_v1_roundtrip_and_openapi_safe_schemas` |
| **LC-16** | `KEEP_DISTINCT` | None | Distinct `crates/michi-link` vs `vendor/michi-link/crates/michi-identity` | Zero submodule repin | `git submodule status --recursive` |
| **LC-17** | `IMPLEMENTED_TESTED` | Deleted duplicate Settings playlist form & upload staging UI; dead `MichiAPI.syncPlaylist` | Single `#qh-playlist-editor` (Playlists) & `#qh-transfer-center-panel` (Michi Link) | Contextual Settings links + action aliases preserved | 48/48 QH gates, 0 DAG cycles |
| **LC-18** | `IMPLEMENTED_TESTED` | Deleted duplicate 92,889 B `michi-micro-server.png` & `FAVICON_PNG` `include_bytes!` | Single `ICON_512_PNG` + ETag in `static_files.rs` | `/static/assets/michi-micro-server.png` serves byte-identical asset + ETag | `static_files::tests::precomputed_etag_returns_304_on_if_none_match` |
| **LC-19** | `IMPLEMENTED_TESTED` | Deleted OpenSubsonic duplicate `tokio::spawn` scan loop; replaced `Notify` race with `watch` | Single `ScanCoordinator` across all 6 scan inputs + RAII `ActiveScanGuard` | Legacy, v1, job worker, OpenSubsonic, integrity cron, watcher re-enable all delegate to `ScanCoordinator` | `test_p4_t07`, `test_tc06` (6-way storm <= 2 passes) |
| **LC-20** | `IMPLEMENTED_TESTED` | Unsupervised FFmpeg child drop; OpenSubsonic double file open on `stream`/`download` | `SupervisedTranscodeStream<G>` + HLS single-flight + `open_track_file_async` single open | Direct Play, Range, AirCat byte-for-byte original, HLS preserved | `test_p4_t09` (0 zombies), `michi-streaming` (30/30), `michi-opensubsonic` (8/8) |
| **LC-21** | `IMPLEMENTED_TESTED` | Raw `Track` on `/api/shared/:code`; unsalted SHA-256 fallback in `shares.rs` | `SharedTrack` DTO + fail-closed Argon2id | Playlist share & track share preserved | `test_p1_t10_share_password_argon2_fail_closed` |
| **LC-22** | `IMPLEMENTED_TESTED` | Swallowed `sync_parent_dir`, unverified `None`/foreign unlink, duplicated publish helpers | `durable_publish.rs` (`RemoveOwnedOutcome`, `O_NOFOLLOW`, `device:inode` proof, `sync_parent_dir`) | AirCat staging/grants/receipts preserved | `test_p3_t06`, `test_tc03`, `aircat_tests` (11/11) |
| **EX-01** | `IMPLEMENTED_TESTED` | Post-commit best-effort journal calls & timestamp-only ordering | Transactional `record_change_tx` + `change_journal.seq` (`migration_061`) + `read_journal_delta_since` | Existing `/api/v1/changes` & `/api/v1/sync/manifest/delta` wire preserved | `test_p2_t04`, `test_tc02` |
| **EX-07** | `IMPLEMENTED_TESTED` | N+1 `get_track` backup, lost playlist/entry IDs on restore, silent FK swallow on `play_history` | Single-tx export + identity-preserving transactional `execute_restore_in_tx` + `restore_reset` | JSON `version: 1` & tar.gz `version: 2` endpoints preserved | `test_p2_t11`, `test_tc04` |
| **R6-E01** | `IMPLEMENTED_TESTED` | `ON CONFLICT(file_path)` PK overwrite, stale `content_hash`, fatal cross-root PK collision | Stable PK + stale hash clear + non-destructive cross-root distinct UUID allocation | Existing track IDs untouched | `test_p2_t04`, `test_tc02` |
| **R6-E02** | `IMPLEMENTED_TESTED` | Blind startup against future/gapped `_migrations` | Additive `migration_061` + non-destructive preflight guard (`CURRENT_SCHEMA_VERSION = 61`) | Historical `001`–`060` preserved untouched | `test_p2_t05`, `test_tc08`, `test_release_gate.py` (34/34) |
| **R6-E03** | `IMPLEMENTED_TESTED` | Silent regeneration of corrupt OR missing `server_id` in existing install | Fail-closed `try_load_or_create_server_id` (checks existing install markers) & `try_load_or_create_cursor_hmac_key` | Fresh installs initialize cleanly | `test_p5_r6_e03`, `test_tc08` |
| **R6-E04** | `IMPLEMENTED_TESTED` | Dummy sleep Sync watchdog & misleading `sync_tx.receiver_count()` metric | Real `SyncPeerHealth` (`configured_peers`, `connected_peers`, `consecutive_failures`, `last_error`) | Watcher, integrity cron, job supervisor kept distinct | `test_tc06`, `michi-sync` (35/35) |
| **R6-E05** | `ADAPTER_RETAINED` | Audited `PRAGMA index_list('synced_files')`: fresh schema 61 has `sqlite_autoindex_synced_files_2` (`UNIQUE(file_hash, server_path)`) plus explicit `idx_synced_files_hash_path` (required by upgraded pre-045 DBs) | Retained `idx_synced_files_hash_path` intentionally rather than adding a speculative migration with negligible gain | Preserves upgrade safety for historical pre-045 DBs | `test_tc08` (`PRAGMA integrity_check == ok`, `foreign_key_check == []`) |
| **R6-E06** | `IMPLEMENTED_TESTED` | Audited `cargo metadata --locked` (22 workspace members, 482 resolved packages) & `cargo tree -p michi-server -d` (118 dup families, 0 new crates added) | Production Docker builds `--package michi-server` only | `michi-client` / `michi-tui` kept as distinct workspace clients | `cargo build --release --locked -p michi-server` |
| **R6-E07** | `BLOCKED_CONTRACT` | Restored R6.1 `CT-01`..`CT-04` + separate `SB01` governance with sanitized JSON & Mobile handoff | `docs/lc-r6.1/MICHI_LINK_CT_PROPOSAL.md` | All frozen Link contracts & pins untouched | TC09 bilateral lab + Mobile Gradle lab |

---

## 3. Acceptance Matrix (`T01`–`T12`) Summary

| Group | Verified Discriminating Tests & Suites | Result | External / Subcase Caveats |
| :---: | :--- | :---: | :--- |
| **T01** | `test_p1_t01`, `test_p1_lc02`, `test_tc01`, `interop_r1_7_3_1_security_tests` (12/12) | **PASS** | — |
| **T02** | `test_p6_sdk_v1_roundtrip_and_openapi_safe_schemas`, `k22_r4_gate_g2_g3_tests` (3/3), `MICHI_LINK_CT_PROPOSAL.md` | **PASS** (producer) | `CT-01`..`CT-04` wire drift classified `PREEXISTING` / `BLOCKED_CONTRACT` |
| **T03** | `test_p2_t04`, `test_tc02`, 100k catalog keyset benchmark (`k22_r4_gate_g2_g3_tests`), `michi-db` (21/21) | **PASS** | — |
| **T04** | `test_p2_t03`, `test_tc01`, `k22_r4_adversarial_tests` (11/11), WebUI 48/48 | **PASS** | — |
| **T05** | `test_p2_t04`, `test_tc02`, `test_p4_t07`, `test_tc06` | **PASS** | — |
| **T06** | `test_p3_t06`, `test_tc03`, `aircat_tests` (11/11), `api` import (16/16) | **PASS** | — |
| **T07** | `test_tc05`, `michi-homeassistant` (7/7), `michi-playback` (22/22), `michi-rooms` (14/14), `michi-sync` (35/35) | **PASS** | Native Mobile MSH unimplemented flows: `BLOCKED_CLIENT` |
| **T08** | `test_p1_t08`, `test_tc01`, `test_p5_lc09`, `test_tc08`, `interop_r1_tests` (7/7), `interop_r1_7_3_1_security_tests` (12/12), Mobile Gradle lab | **PASS** | `SB01 = SIGNOFF_PENDING`, `H20_PHYSICAL = NO-GO` |
| **T09** | `test_p4_t07`, `test_p4_t09`, `test_tc06`, `michi-opensubsonic` (8/8), `michi-scanner` (17/17) | **PASS** | — |
| **T10** | `test_p1_t10`, `test_tc01`, `test_tc03`, `test_tc06`, `michi-streaming` (30/30), `aircat_tests` (11/11) | **PASS** | — |
| **T11** | `test_p2_t05`, `test_p2_t11`, `test_tc02`, `test_tc04`, `test_p5_r6_e03`, `test_tc08`, `test_release_gate.py` (34/34) | **PASS** | Schema 61 cannot downgrade in-place to schema 60 (documented below) |
| **T12** | `run_webui_qh_checks.py` (48/48), `test_webui_k202_gates.py` (11/11), `michi-client` (7/7), `michi-tui` (4/4), Docker AMD64 `docker load` smoke | **PASS** | — |

- **Full Rust Workspace (`cargo test --workspace --locked`)**: **777 passed, 0 failed, 24 ignored** across **80** targets; `cargo fmt --all -- --check` PASS; `cargo clippy --workspace --all-targets --locked -- -D warnings` PASS.

---

## 4. Comparative Resource & Performance Measurements (Same Host, Balanced Profile)

> **Honesty Note**: No artificial savings are claimed where no savings occurred. Binary size and idle RSS increased slightly (`+0.92%` binary, `+1.40 MB` idle RSS median) due to adding durable `import_file_journal`, `change_journal.seq`, `playback_authority`, and `SyncPeerHealth`, while remaining well inside CI Balanced hard limits (`< 50 MB` RSS, `< 16` threads, `< 128` FDs).

| Metric | Audited `main` (`74fdf91c`) | Terminal Candidate (`a7d7f20` / TC08) | Delta / Tradeoff |
| :--- | ---: | ---: | :--- |
| Cargo workspace members / resolved / dup families (`michi-server`) | 22 / 482 / 118 | **22 / 482 / 118** | `0` new dependencies added |
| Release binary (`target/release/michi-server`, `--locked`) | 62,891,400 B (59.98 MiB) | **63,470,032 B (60.53 MiB)** | `+578,632 B` (`+0.92%`, new durability/authority code) |
| Startup latency (Balanced, `resource-budget`) | 461.7 ms | **367.3 ms** | `-94.4 ms` (`< 5000 ms` limit) |
| Idle RSS median / p95 / max (`n=30`, Balanced) | 34.58 / 34.66 / 34.67 MB | **35.98 / 36.08 / 36.08 MB** | `+1.40 MB` median (`< 50.0 MB` hard max) |
| Threads p95 / FDs p95 (`n=30`, Balanced) | 13 / 47 | **14 / 48** | `+1` thread, `+1` FD (`< 16` / `< 128` hard max) |
| 100k Catalog Keyset Start (`p50 / p95 / p99`, `n=25`, **release** profile) | *(1.36 / 1.88 / 2.04 ms in debug #39)* | **0.30 / 0.77 / 1.04 ms** (`296 / 765 / 1038 µs`) | `SEARCH tracks USING INDEX idx_tracks_keyset_r4` |
| 100k Catalog Keyset Middle 50k (`p50 / p95 / p99`, `n=25`, **release** profile) | *(1.35 / 1.63 / 1.90 ms in debug #39)* | **0.29 / 0.38 / 0.47 ms** (`288 / 383 / 466 µs`) | Constant-time B-tree keyset seek |
| 100k Catalog Keyset Tail 99.9k (`p50 / p95 / p99`, `n=25`, **release** profile) | *(1.29 / 1.98 / 2.03 ms in debug #39)* | **0.31 / 0.39 / 0.39 ms** (`310 / 387 / 391 µs`) | Sub-millisecond deep tail (`< 150 ms` gate) |
| WebUI Cold / Warm FCP (`1440x900`, Chromium idle) | — | **116 ms / 44 ms** | Single 22-module deterministic `app.js`, 0 DAG cycles |
| WebUI Settings `#stab-library` DOM nodes (`LC-17`) | 63 nodes | **33 nodes** | `-30` nodes (`-47.6%`, removed duplicate playlist & upload forms) |
| Duplicate embedded PNG asset (`LC-18`) | 92,889 B (1x, deduplicated in #39) | **92,889 B (1x)** | Preserved (`/static/assets/michi-micro-server.png` byte-identical) |
| Docker `linux/amd64` image / TAR size | 844,089,535 B / 225,501,696 B | Measured on final merged `main` SHA | Reported in TC10 closure & `SHA256SUMS` |

---

## 5. Upgrade, Backup, Recovery & Rollback Runbook (Schema `60 -> 61`)

> **CRITICAL SCHEMA WARNING (`60 -> 61`)**:
> This release applies **one additive SQLite migration (`migration_061`)** adding `change_journal.seq`, `change_journal_meta`, and `import_file_journal`.
> **You CANNOT downgrade a schema 61 database in-place to a schema 60 binary** (`74fdf91c` or `118283fb`): the fail-closed migration guard (`R6-E02`) will intentionally refuse startup on schema `61 > 60`. Always take a pre-upgrade `/config` volume backup AND backup bundle before upgrading.

### 5.1 Pre-Upgrade Backup (Mandatory)
1. Export a verified backup bundle while the current version is healthy:
   ```sh
   curl -fsSL -H "Authorization: Bearer <ADMIN_TOKEN>" \
     "https://<HOST>:9443/api/v1/backup/bundle" -o michi-backup-pre-schema61.tar.gz
   ```
2. Stop the running container cleanly so SQLite WAL checkpoints cleanly:
   ```sh
   docker stop -t 15 michi-micro-server
   ```
3. Archive the persistent `/config` directory (preserves `michi.db`, `server_id`, `cursor_hmac.key`, Ed25519 identity, Home root, TLS certificates, grants, and revocations):
   ```sh
   tar -C /path/to/michi -czf michi-config-pre-schema61.tar.gz config
   ```

### 5.2 Staging / Lab Upgrade Verification
1. Verify TAR integrity and load the exact image:
   ```sh
   sha256sum -c SHA256SUMS
   docker load -i michi-micro-server-lc-r6.1-terminal-<sha12>-amd64.tar
   ```
2. Start the candidate container mounting `/music:ro` (read-only), writable `/config` and `/cache`, and explicit import target root if Import/AirCat Push is enabled. **Never disable TLS or mount `/music:rw` globally to work around permissions.**
3. Confirm readiness, schema 61 migration, and preserved persistent identity:
   ```sh
   curl -fsSL "http://<HOST>:9090/health/ready"
   curl -fsSL --cacert /path/to/ca.crt "https://<HOST>:9443/api/v1/server/info" \
     | jq '{version, commit, server_id, michi_id, ready, tls_ready}'
   ```

### 5.3 Safe Rollback to Schema 60 (`74fdf91c` / `118283fb`)
1. Stop the candidate container (`docker stop -t 15 michi-micro-server`).
2. **Option A (Full Exact Rollback — Recommended)**: Restore the pre-upgrade `/config` snapshot (`michi-config-pre-schema61.tar.gz`) containing the schema 60 database and original installation keys, then start the schema 60 image.
3. **Option B (Bundle Restore)**: Start the target version on a clean DB with the **preserved** installation identity keys (`server_id`, `cursor_hmac.key`, Ed25519/TLS files) and restore `michi-backup-pre-schema61.tar.gz` via:
   ```sh
   curl -fsSL -X POST -H "Authorization: Bearer <ADMIN_TOKEN>" \
     -H "Content-Type: application/gzip" \
     --data-binary @michi-backup-pre-schema61.tar.gz \
     "https://<HOST>:9443/api/v1/backup/bundle"
   ```
   - On schema 61 candidates, restore reports `restore_mode: "identity_preserving"` (exact `playlist_id`, `entry_id`, duplicate order, monotonic `version`) for v2/enriched bundles or `"legacy_import_reconstructed"` for legacy pre-TC04 bundles, records `restore_reset` in `change_journal_meta`, and **never** reactivates revoked shares, grants, or Home revocations.

### 5.4 Persistent Identity Recovery (`R6-E03`)
- Startup fails closed if `/config/server_id` or `/config/cursor_hmac.key` is corrupt OR if `server_id` is missing while server-generated post-boot identity/key markers (`cursor_hmac.key`, `receiver_credentials.key`, `identity.key`, `michi_identity.json`, `home_root.json`, `home_identity.json`) are already present (while preserving pre-provisioned first boots and authentic legacy pre-identity `v0.2.0` DB-only upgrades).
- **Never delete `server_id` or reset revocations to "fix" pairing.** Restore the original `/config/server_id` (and `cursor_hmac.key`) from your `/config` backup, verify file ownership/permissions, and restart cleanly.

---

## 6. Sprint Definitivo R1.1 Residual Defect Closure (`SD01`–`SD08` / `AD01`–`AD18`)

Executed on `fix/micro-server-terminal-stabilization` over PR #40 baseline `2b2ad6949d40f12e701868c9bfb4c3bed72720e2`:

| Package | Acceptance IDs | Residual Defect Closed & Authority | Discriminating Verification | Status |
| :---: | :---: | :--- | :--- | :---: |
| **SD01** | `AD01`, `AD02` | Eliminated silent 5,000-track truncation on `GET /api/v1/sync/manifest/delta` via single-snapshot bounded 500-row keyset JSON streaming (`Body::from_stream`, bounded channel cap 4, mid-stream abort without closing `]}`), explicit `409 DELTA_WINDOW_EXCEEDED` for `> 500` `since` changes, and post-prune `since_seq=0` `ResetRequired` guard | `test_sd01_sync_delta_completeness_streaming_and_journal_overflow_ad01_ad02` (5,001 & 10,005 tracks), `michi-db` (21/21) | `IMPLEMENTED_TESTED` |
| **SD02** | `AD03`, `AD04` | Replaced blind `remove_file(tmp)` in AirCat Push recovery with proven-inode `remove_owned_temp_for_journal` (quarantines unproven/foreign/symlink files) and fail-closed `None => false` on `FILE_VISIBLE`/`PUBLISHED_FILE`/`INDEX_PENDING`; typed `Result<JournalRollbackOutcome, String>` rollback in `import.rs` returning `409 ROLLBACK_RECONCILIATION_REQUIRED` preserving staging/journal; full-manifest/durable-count guard before startup forward commit | `test_sd02_aircat_temp_ownership_fail_closed_and_import_rollback_reconciliation_ad03_ad04`, `test_tc03`, `aircat_tests` (11/11), `api` import (16/16) | `IMPLEMENTED_TESTED` |
| **SD03** | `AD05`, `AD06` | Validated `resolved_track` and `resolve_output` BEFORE mutating volume in `ApplyLegacyState` (`playback_authority.rs`); authentic HMAC-signed `search_v1` cursor upgrade detection returning `409 STALE_CURSOR` (`cursor_version_migrated: true`) while forged/mismatched tokens remain `400 INVALID_CURSOR`; race-free `ScanCoordinator` preserving late disjoint roots A/B/C and inherited pending roots on leader cancellation | `test_sd03_composite_playback_preconditions_search_v1_upgrade_and_disjoint_scan_ad05_ad06`, `test_tc05`, `test_tc06` | `IMPLEMENTED_TESTED` |
| **SD04** | `AD07`–`AD10` | Fail-closed `422 MISSING_PLAYLIST_OWNER` before mutation in `backup.rs` (propagating SQL errors, no `unwrap_or_default()`) + rotated/deleted share privacy preservation on restore; 4-way manifest JSON Schema vs OpenAPI conflict matrix in `MICHI_LINK_CT_PROPOSAL.md`; real isolated Docker `60 -> 61 -> rollback-with-revocation-reconciliation` lab & live Mobile Gradle HTTPS lab on final TAR | `test_sd04_backup_restore_playlist_owner_validation_and_rotated_share_privacy`, `test_tc04`, isolated Docker lab (`SD08`) | `IMPLEMENTED_TESTED` |
| **SD05** | `AD11`–`AD13` | Editorial Album Detail Header (`#qh-album-detail-header`, Play + instant Back to Albums restoring focus to `[data-album-id]`), bounded single-retry `409 STALE_CURSOR` recovery in Library/Search, Queue tabular index + elevated active row + Up Next pill, localized Smart Playlist provenance badge (`star` Fluent SVG) | 48/48 QH gates, K20.1/K20.2 (28/28), 15/15 K22-R4 journeys, Chromium + Firefox live DOM | `IMPLEMENTED_TESTED` |
| **SD06** | `AD14` | Transfer Center `.is-selected` + `aria-current="true"` persistence, honest `FAILED`/`QUARANTINED`/`RECONCILIATION_REQUIRED` error badges & summary pill, and 9-locale Settings Maintenance schema `60 -> 61` rollback advisory (`#qh-backup-schema-advisory`, updated `QH_LOCALE_SCHEMA_SHA256`) without duplicating withdrawn forms or adding `.btn-primary` in `#page-michilink` | 48/48 QH gates, 928 keys x 9 locales, 94/94 action contracts, 0 DAG violations | `IMPLEMENTED_TESTED` |
| **SD07** | `AD15`, `AD16` | Balanced resource budget (`n=30`): startup `372.5 ms`, idle RSS median `35.42 MB` (`-0.56 MB` vs `2b2ad694`), p95 `35.50 MB`, threads `14`, FDs `47`; 100k keyset tail p95 `388 µs`; WebUI `n=20` cold FCP/LCP p50 `84 ms` / warm auth CLS p95 `0.062`; 150-cycle 100k+WS stability (`+1` listener, `+0.77 MiB` JS heap, 50 bounded DOM rows); Chromium `151` + Firefox `153` PASS (`0px` overflow across 320–1920 & 200% zoom, 0 emojis, 0 runtime errors); Linux WebKit `NOT_RUN_HOST_DEPS_MISSING`, `NATIVE_SAFARI = NOT_RUN_EXTERNAL_PLATFORM` | `sd07_resource_budget.json`, `sd07_catalog_scale_100k.json`, `sd07_webui_perf_150cycles.json`, `sd07_multiengine_a11y.json` | `IMPLEMENTED_TESTED` |
| **SD08** | `AD17`, `AD18` | Unified operator runbook & handoff, full workspace & CI 24/24 PASS, single protected PR merge, final `linux/amd64` TAR (`docker load` + strict-TLS smoke + Mobile Gradle lab + isolated `60 -> 61 -> rollback` lab), tree-verified patches (`2b2ad694`, `118283fb`, `b55573fd`), `SHA256SUMS`, and PR #38 read-only update notes | Final merged `main` CI 24/24 + `target/release-evidence/k22-r4/final/SHA256SUMS` | `IN_PROGRESS` |
