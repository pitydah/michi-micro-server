# Android Implementation Handoff for OpenCode (`pitydah/michi-music-mobile`) — R1.7.2 Final Lockdown

> **READ-ONLY AUDIT BASELINE**: `pitydah/michi-music-mobile` (`master` @ `f07e53e8e07d84e25cf63e962f837842ed6cd3c1`, LOTE 05 CI `46203961122` PASS, LOTE 06 `Michi06LabTlsTest` PASS against R1.7.1 canonical container).
> **STATUS**: `MICHI_MUSIC_MOBILE_INTEROP_IMPLEMENTATION = LOTE_06_IN_PROGRESS` (OpenCode is the sole authorized implementer for Mobile).
> **NORMATIVE PIN**: `pitydah/michi-link` (`main` @ `c21692c8a47e6d141df8d3a26fed619a1cc531ff`, CI `46214512743` **6/6 PASS** — `LINK_CONTRACT_LOCKED`).

## 1. Workarounds OpenCode Can Now DELETE in Mobile (Resolved at Server Origin in R1.5)

| Ticket | Former Workaround in Mobile | Permanent Server-First Contract in R1.5 |
| --- | --- | --- |
| **MS-001 / R15-01** | Mobile correctly ignored wrong `AUTH_STATE_MACHINE.md` domains and implemented normative `michi-link-*` transcripts. | `AUTH_STATE_MACHINE.md`, `CONTRACT_INDEX.md`, and `ANDROID_IMPLEMENTATION_HANDOFF.md` are now byte-exact with all 5 normative domains (`michi-link-home-enrollment-pop-v1`, `michi-link-device-auth-v1`, `michi-link-server-auth-v1`, `michi-link-membership-v1`, `michi-link-revocation-v1`) and `MICHI-AIRCAT-GRANT-V1`, enforced by CI gate `test_r15_01_crypto_docs_match_normative_michi_identity_constants_and_vectors`. **Zero crypto changes needed in `HomeAuthCrypto.kt`.** |
| **MS-002 / ML-003 / R15-02** | 3-step `GET /queue` → resolve `queue_item_id` to `index` → `POST /queue/jump { index }` (TOCTOU race). | Send single atomic `POST /api/v1/queue/jump` with `{ "queue_item_id": "<uuid>", "expected_queue_version": v, "server_boot_id": bootId }`. Remove client-side index lookup workaround. |
| **MS-003 / ML-003 / R15-03** | Client-side append + reorder dance to implement "Play Next". | Send single atomic `POST /api/v1/queue/items` with `{ "track_ids": [...], "position": "next" }` (or `"after_item_id": "<uuid>"`) + optional preconditions. Read exact inserted IDs from `added_item_ids` / `added_items`. |
| **MS-004 / ML-004 / R15-07** | Client translation of `resume`, `play`+`track_id`, `shuffle`+`enabled`, `repeat`+`mode` into workarounds. | Send canonical `POST /api/v1/playback/control` directly: `resume`, `play`+`track_id`, `shuffle`+`enabled`, `repeat`+`mode`, `mute`/`unmute` (deterministic `previous_volume` restore). Read canonical `repeat_mode`/`shuffle_enabled` from `/queue/repeat` and `/queue/shuffle`. |
| **ML-001 / ML-002 / R15-08** | Defensive casting / partial DTO handling for Home Roster & `desktop` devices. | `HomeDeviceRosterDto` (`michi-identity`) and `GET /api/v1/home/roster` match `home-device-roster.schema.json` 100%, `desktop` + `player` are valid `device_type` values everywhere, and `receiver_id` never contaminates `device_michi_id`. |
| **R15-04 & R15-11** | Guessing server restarts or working around `state == "paused"` when idle. | Track `server_boot_id` from `/api/v1/server/info`, `/api/v1/queue`, and `/api/v1/playback/state`; handle `409 SERVER_BOOT_MISMATCH` / `QUEUE_ID_MISMATCH` / `QUEUE_VERSION_CONFLICT`; consume truthful `state` (`stopped`, `preparing`, `playing`, `paused`, `ended`, `error`), nullable `track_id`/`current_track`/`duration_ms`/`current_index`, and `muted`/`previous_volume`. |

## 2. Exact Next Implementation Steps for OpenCode

1. **Sync `michi-link` Contract Reference** to `c21692c8a47e6d141df8d3a26fed619a1cc531ff` (`LINK_CONTRACT_LOCKED`, zero wire breaking changes to ML-006 or `v1-lite`) and validate Kotlin against the extended `ml006-client-presence-vectors.json` vectors (Unicode/escaped `device_name`, optional `michi_home_id`, signed `endpoint_client`, and temporal ordering rules) plus `r15-queue-playback-vectors.json` and `r16-universal-discovery-vectors.json`.
2. **Adopt Zero-Configuration Dual-Transport Discovery (R1.6)**:
   - **Whisker UDP Multicast (`224.0.0.167:53318`)**: Existing `LinkDiscovery.kt` + `LinkAnnounceSourceBindingPolicy` now matches the server's per-interface `IP_MULTICAST_IF` broadcast (`announce.host == UDP source IP`, fast `0s/2s/5s` bootstrap burst → `< 5s` detection).
   - **mDNS / Android `NsdManager` (`_michi-link._tcp.`)**: Add `NsdManager` browser alongside Whisker to close the documented Mobile discovery gap; validate `BLAKE3(public_key) == michi_id` from secret-free TXT properties (`mdns-txt-record.schema.json`), deduplicate by `michi_id`, and confirm via `GET /api/v1/server/info` (parsing `device_type`, `ready`, `tls_ready`, `tls_port`, `discovery`).
   - **Fresh-Server Readiness UX**: When `ready == true && tls_ready == false`, show the discovered server as reachable on LAN with an explicit "HTTPS not configured yet on server — Home/AirCat unavailable until TLS is enabled" badge rather than failing discovery.
   - **Optional Diagnostics**: Query `GET /api/v1/discovery/status` (unauthenticated, zero secrets) to surface `bridge_isolation_detected` or interface warnings in Mobile diagnostics.
3. **Adopt Atomic Queue & Preconditions in `LinkClient` / Remote Control Adapter**:
   - Parse `server_boot_id` in `ServerInfoDto`, `QueueDto`, and `PlaybackStateDto`.
   - Switch remote jump to `POST /api/v1/queue/jump { queue_item_id, expected_queue_version, server_boot_id }`.
   - Switch Play Next to `POST /api/v1/queue/items { track_ids, position: "next", expected_queue_version, server_boot_id }`.
   - Handle `409 SERVER_BOOT_MISMATCH` / `QUEUE_ID_MISMATCH` / `QUEUE_VERSION_CONFLICT` by refreshing queue + server info before retrying; on `503 QUEUE_DEGRADED`, keep pause/stop/volume/mute/unmute controls available and offer reconcile.
4. **Adopt R1.5/R1.6 Playback Control Parity & Truthful Lifecycle**:
   - Use direct `resume`, `play`+`track_id`, `shuffle`+`enabled`, `repeat`+`mode`, `mute`/`unmute` on `POST /api/v1/playback/control`.
   - Consume nullable `track_id`, `current_track`, `duration_ms`, `current_index`, `muted`, `previous_volume`, and `state: "stopped"|"preparing"|"playing"|"paused"|"ended"|"error"`.
5. **Enforce Single-Session Replacement, Multi-Server Isolation & Multi-Boot Recovery**:
   - Store `michi_home_*` session tokens strictly keyed by `server_michi_id` (never reuse Server A's bearer token on Server B even within the same Home).
   - On `401` after server restart, session expiry (including before resuming an AirCat `Range` chunk), or concurrent re-auth, re-authenticate cleanly using persisted `membership` (`POST /api/v1/auth/challenge` → `/api/v1/auth/session`) and atomically overwrite the stored `michi_home_*` bearer token.
   - On `403 MEMBER_REVOKED`, immediately wipe both `michi_home_*` token AND persisted `membership`.
6. **Physical LAN / ZimaOS E2E Validation (Level E)**:
   - Execute the physical test recipe in `docs/ANDROID_INTEROP_READINESS_R1_6.md` (including `michi-discovery-probe` on CachyOS Fish + live ZimaOS host-network container + real Android device) to promote `ANDROID_REAL_DEVICE_E2E` and `ZIMAOS_ANDROID_PHYSICAL_E2E` from `NOT_RUN` to verified.
