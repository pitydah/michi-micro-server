# Android Implementation Handoff for OpenCode (`pitydah/michi-music-mobile`) — R1.5

> **READ-ONLY AUDIT BASELINE**: `pitydah/michi-music-mobile` (`master` @ `64db675e9f64dfc0148d0ef9fa5fe6e394d2895e`, MIM commit `d4082d6f`, CI run `46068074299` 9/9 PASS).
> **STATUS**: `MICHI_MUSIC_MOBILE_INTEROP_IMPLEMENTATION = PARTIAL_IN_PROGRESS` (OpenCode is the sole authorized implementer for Mobile).
> **NORMATIVE PIN**: `pitydah/michi-link` (`main` @ `ea76ee0e3ffabf23c921db71454cd6294b7ae960`, CI `46084279830` PASS).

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

1. **Sync `michi-link` Contract Reference** to `ea76ee0e3ffabf23c921db71454cd6294b7ae960` and add JVM contract tests against `tests/vectors/interop/r15-queue-playback-vectors.json` (keeping `HomeAuthCryptoTest` against `micro-mobile-interop-vectors.json` 100% green).
2. **Adopt Atomic Queue & Preconditions in `LinkClient` / Remote Control Adapter**:
   - Parse `server_boot_id` in `ServerInfoDto`, `QueueDto`, and `PlaybackStateDto`.
   - Switch remote jump to `POST /api/v1/queue/jump { queue_item_id, expected_queue_version, server_boot_id }`.
   - Switch Play Next to `POST /api/v1/queue/items { track_ids, position: "next", expected_queue_version, server_boot_id }`.
   - Handle `409 SERVER_BOOT_MISMATCH` / `QUEUE_ID_MISMATCH` / `QUEUE_VERSION_CONFLICT` by refreshing queue + server info before retrying.
3. **Adopt R1.5 Playback Control Parity & Truthful Lifecycle**:
   - Use direct `resume`, `play`+`track_id`, `shuffle`+`enabled`, `repeat`+`mode`, `mute`/`unmute` on `POST /api/v1/playback/control`.
   - Consume nullable `track_id`, `current_track`, `duration_ms`, `current_index`, `muted`, `previous_volume`, and `state: "stopped"|"preparing"|"playing"|"paused"|"ended"|"error"`.
4. **Enforce Single-Session Replacement & Multi-Boot Recovery**:
   - On `401` after server restart or concurrent re-auth, re-authenticate cleanly using persisted `membership` (`POST /api/v1/auth/challenge` → `/api/v1/auth/session`) and atomically overwrite the stored `michi_home_*` bearer token.
   - On `403 MEMBER_REVOKED`, immediately wipe both `michi_home_*` token AND persisted `membership`.
5. **Physical LAN / ZimaOS E2E Validation**:
   - Execute the physical test recipe in `docs/ANDROID_INTEROP_READINESS_R1_4.md` against a live ZimaOS / Docker Micro Server and real Android device to promote `ANDROID_REAL_DEVICE_E2E` and `ZIMAOS_ANDROID_PHYSICAL_E2E` from `NOT_RUN` to verified.
