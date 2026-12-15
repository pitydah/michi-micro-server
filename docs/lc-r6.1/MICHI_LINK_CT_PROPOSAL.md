# Michi Link — Contractual Evolution Proposal & Bilateral Interop Matrix (LC-R6.1 Track C)

> **Governance Notice**: **PROPOSAL ONLY — NO WIRE CHANGES AUTHORIZED.**
> `vendor/michi-link` (`c21692c8a47e6d141df8d3a26fed619a1cc531ff`), `vendor/michi-music-stream` (`c7b80f588369cb02179ebbc987944ff40eb9248b`), `/home/cristian/michi-link`, and `/home/cristian/michi-music-mobile` (audited baseline `origin/master` `425a22074d4e5c550791470930269f0eca379ae5`, local `master` `ae66a4f854d22ea62cb9dab92612fbdd0e5c0852`) remain **STRICTLY FROZEN / READ-ONLY**.
> Micro Server did **NOT** unilaterally modify frozen wire contracts, update submodule pins, retire active compatibility endpoints, or emit `features.pair_start_v1`.

## 0. Numbering Reconciliation (Original R6.1 vs PR #39 Draft)

PR #39 accidentally collapsed `CT-01`/`CT-02` together, promoted artists/keyset to `CT-02`, and replaced `CT-04` (DTO/units) with `SB01` (QR). This document restores the normative R6.1 identifiers:

| Normative R6.1 ID | Scope | PR #39 Draft Mapping | Current Classification |
| :---: | :--- | :--- | :--- |
| **CT-01** | `GET /api/v1/sync/manifest` | Merged into #39 `CT-01` | `PREEXISTING` + `BLOCKED_CONTRACT` |
| **CT-02** | `GET /api/v1/sync/manifest/delta` vs `POST /sync/delta` & durable journal cursor | Merged into #39 `CT-01` | `PREEXISTING` + `BLOCKED_CONTRACT` |
| **CT-03** | `POST /api/v1/sync/state` vs `POST /playback/sync/state` & metadata sync separation | #39 `CT-03` | `SECURITY_CORRECTION` (principal binding) + `PREEXISTING` + `BLOCKED_CONTRACT` |
| **CT-04** | Catalog/Track/Stats DTO fields, units, nullability & subpoint `/api/v1/artists` + `cur2_*` parity | Omitted in #39 (artists split to #39 `CT-02`) | `PRESERVED` (wire) + `PREEXISTING` + `BLOCKED_CONTRACT` |
| **SB01** *(separate)* | QR `SERVER_CODE` / `features.pair_start_v1` governance | Misnumbered as #39 `CT-04` | `BLOCKED_CONTRACT` (`SIGNOFF_PENDING`) |

---

## 1. Contractual Discrepancies (`CT-01` .. `CT-04`)

### CT-01 — Sync Manifest (`GET /api/v1/sync/manifest`)
- **Classification**: `PREEXISTING` / `BLOCKED_CONTRACT` (Micro Server internal SQL paging bounded in TC02; wire shape `PRESERVED`).
- **Exact References**:
  - **Micro Server Producer**: `crates/michi-api/src/routes/v1/sync.rs:510-567` (`sync_manifest_handler`, bounded single-tx `michi_db::get_tracks_manifest_paged`, default `limit=1000`, `offset=0`).
  - **Mobile Consumer**: `michi-link-client/src/main/java/org/michimusic/link/LinkClient.kt:1549-1557` (`fetchSyncManifest(deviceId)` — single unpaginated `GET /api/v1/sync/manifest?device_id=...`), `dto/SyncManifestDto.kt:11-92` (`SyncManifestDto` + `ManifestTrackDto`).
  - **Frozen Michi Link OpenAPI**: `openapi/michi-link-v1.yaml:3084-3101`, `5869-5905` (`SyncManifest` requires `cursor`, `tracks_checksum`, `albums_checksum`, `artists_checksum`, `playlists_checksum`).
  - **Frozen Michi Link JSON Schema**: `vendor/michi-link/schemas/sync-manifest.schema.json:7-28` (`required: ["cursor", "generated_at", "tracks"]`, `additionalProperties: false`, `tracks` referencing `track.schema.json` — directly contradicting `openapi/michi-link-v1.yaml` within the same frozen `c21692c8` pin!).
- **Observed Wire Payloads (Sanitized)**:
  - *Micro Server actual response*:
    ```json
    {
      "tracks": [
        {
          "track_id": "00000000-0000-4000-8000-000000000001",
          "title": "Sample Track",
          "artist": "Sample Artist",
          "album": "Sample Album",
          "duration_ms": 215000,
          "artwork_id": null
        }
      ],
      "total": 1,
      "limit": 1000,
      "offset": 0,
      "has_more": false,
      "cursor": 1
    }
    ```
  - *Mobile `SyncManifestDto` expected fields*: `cursor: String`, `manifest_id: String`, `total_tracks: Int`, `total_size: Long`, `tracks: List<ManifestTrackDto>` (expects `size: Long`, `format: String`, `duration: Int`, `cover_id: String`, `checksum: String?`, `download_path: String`).
  - *Michi Link OpenAPI `SyncManifest`*: `cursor: string`, `tracks_checksum`, `albums_checksum`, `artists_checksum`, `playlists_checksum`, `updated_at`.
  - *Michi Link JSON Schema `sync-manifest.schema.json`*: `cursor: string`, `generated_at: date-time`, `tracks: Track[]` (`additionalProperties: false`).
- **Discrepancy**: Four-way drift — Micro Server returns paginated JSON with numeric `cursor`, `total`, `duration_ms`, and `artwork_id`; Mobile issues a single call expecting `cursor: String`, `manifest_id`, `total_tracks`, `total_size`, `duration`, `cover_id`; Michi Link OpenAPI defines a checksum-only envelope; Michi Link JSON Schema defines a full-array `generated_at + tracks` envelope with `additionalProperties: false`.
- **Proposed Bilateral Resolution (Do NOT ship unilaterally)**:
  1. Agree in `michi-link` v1.x on an explicit snapshot-consistent paginated manifest envelope with opaque string `cursor`, `snapshot_seq`, `total_tracks`, `total_size`, `has_more`, and typed `ManifestTrack` metadata (`duration_ms`, `size_bytes`, `format`, `cover_id`, `content_hash`).
  2. Rollout order: (a) ratify schema in `michi-link` → (b) Micro Server implements v1.x negotiated version (preserving current response under legacy callers) → (c) Mobile updates `fetchSyncManifest` loop to follow `has_more`/`cursor` until completion.

### CT-02 — Sync Manifest Delta (`GET /api/v1/sync/manifest/delta` vs `POST /sync/delta`)
- **Classification**: `PREEXISTING` / `BLOCKED_CONTRACT` (durable monotonic journal service implemented internally in TC02 via `migration_061` `change_journal.seq` + `change_journal_meta` + `read_journal_delta_since`, wire endpoint `PRESERVED`).
- **Exact References**:
  - **Micro Server Producer**: `crates/michi-api/src/routes/v1/sync.rs:569-660` (`sync_manifest_delta_handler`); internal durable journal API in `crates/michi-db/src/lib.rs` (`read_journal_delta_since` returning `Continuation`/`NoMore`/`ResetRequired`).
  - **Mobile Consumer**: `michi-link-client/src/main/java/org/michimusic/link/LinkClient.kt:1559-1569` (`fetchSyncManifestDelta(deviceId, cursor)` calling `GET /api/v1/sync/manifest/delta?device_id=...&cursor=...` and deserializing `SyncManifestDto` where `updated: List<ManifestTrackDto>`, `playlists_updated: List<ManifestPlaylistDto>`, `cursor: String`).
  - **Frozen Michi Link OpenAPI**: `openapi/michi-link-v1.yaml:3103-3128`, `5909-6031` (`POST /sync/delta` with `{ cursor: string }` returning `SyncDelta { cursor, added: SyncDeltaEntity[], updated: SyncDeltaEntity[], deleted: SyncDeltaDeletedEntity[], playlists_updated: SyncDeltaPlaylistUpdate[] }`).
- **Observed Wire Payloads (Sanitized)**:
  - *Micro Server actual response*:
    ```json
    {
      "added": [
        { "track_id": "00000000-0000-4000-8000-000000000001", "title": "Sample Track", "artist": "Sample Artist", "album": "Sample Album", "duration_ms": 215000, "artwork_id": null }
      ],
      "deleted": [],
      "updated": [],
      "playlists_updated": false,
      "cursor": 1,
      "total": 1
    }
    ```
- **Discrepancy**:
  - Micro Server returns `updated: string[]` (IDs only), `playlists_updated: bool`, and numeric `cursor` (offset-like count) + timestamp `since` query; it does **NOT** yet expose `reset_required` on the wire (explicitly NOT claimed as wire-consumed).
  - Mobile expects `updated: List<ManifestTrackDto>`, `playlists_updated: List<ManifestPlaylistDto>`, `cursor: String` — deserializing Micro Server's `playlists_updated: false` or `updated: ["uuid"]` fails Kotlinx serialization.
  - Michi Link OpenAPI specifies `POST /sync/delta` with typed `SyncDeltaEntity` objects.
- **Proposed Bilateral Resolution (Do NOT ship unilaterally)**:
  1. Ratify a durable sequence-backed delta endpoint in `michi-link` wired directly to Micro Server's TC02 `read_journal_delta_since` (`change_journal.seq` + `change_journal_meta`).
  2. Include `cursor` (opaque string encoding monotonic `seq`), `entity_type`, full typed objects for `added`/`updated`, tombstone IDs for `deleted`, `has_more`, and explicit `reset_required: bool` + `reset_reason` (`restore_reset` / `delete_all` / `retention_pruned`) so clients trigger a clean full resync instead of silently skipping changes.
  3. Never reinterpret legacy numeric/timestamp cursors as `change_journal.seq`.

### CT-03 — `POST /api/v1/sync/state` Principal Binding & Metadata Batch Separation
- **Classification**: `SECURITY_CORRECTION` (non-admin `403 DEVICE_IDENTITY_MISMATCH` + rejection of ambiguous bodies) + `PREEXISTING` + `BLOCKED_CONTRACT`.
- **Exact References**:
  - **Micro Server Producer**: `crates/michi-api/src/routes/v1/sync.rs:662-778` (`sync_state_handler` expects peer playback fields `{ track_id, position_ms, playing, volume, device_id, ... }`, enforces `400 DEVICE_ID_REQUIRED` and `403 DEVICE_IDENTITY_MISMATCH` for non-admin callers).
  - **Mobile Consumer**: `michi-link-client/src/main/java/org/michimusic/link/LinkClient.kt:1571-1589` (`syncState(entries: List<SyncStateEntry>)` posts `{ "tracks": [{ "track_id": "...", "play_count": 1, "favorite": true }] }` to `POST /api/v1/sync/state` and parses `{ "synced": Int }`).
  - **Frozen Michi Link OpenAPI**: `openapi/michi-link-v1.yaml:2143-2180`, `6035-6075` (`POST /playback/sync/state` with `SyncStateRequest` for multi-room playback synchronization).
- **Observed Behavior**:
  - Submitting Mobile's `{ "tracks": [...] }` body to Micro Server's `POST /api/v1/sync/state` returns `422 Unprocessable Entity` (never silently accepted as playback state and never returns fake `{ "synced": N }`).
  - Submitting a foreign `device_id` as a non-admin returns `403 DEVICE_IDENTITY_MISMATCH`.
- **Proposed Bilateral Resolution (Do NOT ship unilaterally)**:
  1. Keep `POST /api/v1/sync/state` (and OpenAPI `/playback/sync/state`) strictly scoped to peer playback synchronization with caller principal binding.
  2. Introduce a separate ratified endpoint in `michi-link` (e.g. `POST /api/v1/sync/metadata` or `POST /api/v1/library/activity/batch`) dedicated to favorites/play-count batch reconciliation, with explicit scope (`library.write` / `sync.write`), idempotency keys, and `{ "synced": N, "rejected": [...] }` response.

### CT-04 — Catalog/Track/Stats DTO Field & Unit Alignment + `/api/v1/artists` & `cur2_*` Parity
- **Classification**: `PRESERVED` (active wire preserved with zero `file_path` exposure) + `PREEXISTING` + `BLOCKED_CONTRACT`.
- **Exact References**:
  - **Micro Server Producer**: `crates/michi-core/src/lib.rs` (`SafeTrack`, `SharedTrack`), `crates/michi-api/src/routes/v1/library.rs`, `crates/michi-api/src/library.rs`, `crates/michi-api/src/openapi.rs`, `crates/michi-client/src/lib.rs`.
  - **Mobile Consumer**: `michi-link-client/src/main/java/org/michimusic/link/dto/SyncManifestDto.kt:52-92`, `michi-link-client/src/main/java/org/michimusic/link/dto/ServerInfoDto.kt`, `LinkClient.kt`.
- **Concrete Field / Unit / Nullability Matrix**:
  | Concept | Micro Server `/api/v1/*` (`SafeTrack` / catalog) | Mobile `ManifestTrackDto` / legacy DTOs | Discrepancy / Action |
  | :--- | :--- | :--- | :--- |
  | Duration | `duration_ms: i64` (milliseconds) | `duration: Int` (seconds or ms depending on DTO) | Standardize explicitly on `duration_ms` (integer ms, nullable/0-free contract) |
  | File size | `file_size: Option<i64>` (bytes) | `size: Long` (bytes) | Align canonical field name (`size_bytes` vs `file_size`/`size`) |
  | Cover / artwork | `cover_id: Option<String>` (tracks/albums) vs `artwork_id` (sync manifest) | `cover_id: String` (default `""`) | Standardize `cover_id: string \| null` across both catalog and sync |
  | Library stats | `total_tracks` / `tracks` across v1/legacy stats | `total_tracks` | Publish canonical nullable/typed schema in `michi-link` |
  | Track ID scope | Per-server UUID (`tracks.id`), independent per server source | AirCat v1 uses `logical_track_id` + `remote_track_id` | Preserve per-source independence (two servers may share content hash with distinct source-scoped IDs) |
  | Pagination envelopes | `cur2_*` HMAC keyset on `/api/v1/tracks`, `/api/v1/albums`, `/api/v1/playlists`, `/api/v1/search` (`items` + legacy collection alias); `limit`/`offset` on legacy `/api/*` | Single-shot or `page`/`pageSize` in older callers | Do NOT claim `cur2_*` exists on routes that do not implement it; ratify uniform keyset envelope |
  | Artists & bulk routes (`LC-14` subpoint) | Legacy `/api/artists` and `/api/artists/:artist` retained as SQL-bounded adapters (no `/api/v1/artists` yet) | No ratified `/api/v1/artists` v1 contract | Propose `GET /api/v1/artists` (paginated) + `GET /api/v1/artists/:name/tracks` in `michi-link`; retain `/api/artists*` until consumer migration completes |

---

## 2. Separate Governance Dependency — `SB01` (QR `SERVER_CODE` / `pair_start_v1`)

- **Status**: `BLOCKED_CONTRACT` (`SB01 = SIGNOFF_PENDING`).
- **Not part of `CT-04`**: Tracked separately from DTO/units alignment.
- **Preserved Runtime Truth**:
  - `GET /api/v1/server/info` omits `features.pair_start_v1` and keeps `auth.strategy = "SERVER_CODE"`, `home`, `pin`, and QR pairing adapters (`/api/v1/pair/qr*`) active.
  - Home pairing remains strictly HTTPS + CA/SPKI verified (never plaintext, never QR fallback).
  - Any future emission of `features.pair_start_v1` or sunset of `SERVER_CODE` requires joint sign-off across `michi-link`, `michi-music-mobile`, and `michi-micro-server`.

---

## 3. Bilateral Interoperability Verification Summary & Handoff for OpenCode (Mobile)

### Verification Status by Surface
| Area | Evidence Source | Result | Classification |
| :--- | :--- | :---: | :--- |
| Home membership, PIN pairing, SPKI/CA strict TLS, LinkClient DTOs | Live Docker HTTPS + read-only Mobile Gradle (`:michi-link-client:testDebugUnitTest`, `R1732HomeMembershipLabTest`, `R1732PinLabTest`, `PairingDiagnosticsTest`, `HomePairingDecisionTest`) | Executed on final candidate TAR (see TC10 report) | `PRESERVED` |
| Minimal Home `aircat/status` (200), conservative default deny (403), explicit grant + `cur2_*` paging, post-revoke 401 | `verify_r4_bilateral_https_lab.py` against final candidate container + `interop_r1_7_3_1_security_tests` (12/12) | PASS | `PRESERVED` + `SECURITY_CORRECTION` |
| AirCat original Range / `If-Range` / `ETag` / `Content-Range` / grant / SHA-256 receipt / Push 202→retry→published | `aircat_tests` (11/11), `lc_r6_1_consolidation_tests` (21/21), `k22_r4_adversarial_tests` (11/11) | PASS (producer verified) | `PRESERVED` (`BLOCKED_CLIENT` for unimplemented native Mobile MSH flows) |
| Sync manifest/delta/state (`CT-01`..`CT-03`) | Producer tests + Kotlin DTO inspection (`LinkClient.kt:1549-1589`, `SyncManifestDto.kt:11-108`) | Incompatible wire shapes documented; no silent corruption | `PREEXISTING` + `BLOCKED_CONTRACT` |
| `michi-client` SDK & `michi-tui` v1 roundtrip + `/api/artists` adapter | `test_p6_sdk_v1_roundtrip_and_openapi_safe_schemas`, `michi-client` (7/7), `michi-tui` (4/4) | PASS | `PRESERVED` |
| Stream / Receiver / Snapcast / MQTT contracts | CI contract & real-broker suites (`ci-stream-contract`, `ci-receiver-contract-simulator`, `ci-snapserver-real`, `ci-mosquitto-real`) | PASS in CI | `PRESERVED` (no physical receiver hardware test) |
| Physical ZimaOS + Android handset (`H20_PHYSICAL`) | No physical hardware connected in this environment | **NO-GO** | `BLOCKED_DEVICE` (`NOT_RUN_ENVIRONMENT`) |

### Concrete Handoff for OpenCode (Michi Music Mobile — After `michi-link` Ratification)
1. **Wait for `michi-link` v1.x schema ratification** on `CT-01`..`CT-04` and `SB01` before modifying client wire calls.
2. **`CT-01` (`LinkClient.kt:1549`)**: Update `fetchSyncManifest` to iterate paginated responses using opaque string `cursor` and `has_more` until completion; align `ManifestTrackDto` field names (`duration_ms`, `size_bytes`, `cover_id`).
3. **`CT-02` (`LinkClient.kt:1559`, `SyncManifestDto.kt:27-35`)**: Update `fetchSyncManifestDelta` to consume the ratified durable sequence delta envelope, including handling `reset_required: true` by triggering a full manifest resync rather than reusing stale cursors.
4. **`CT-03` (`LinkClient.kt:1571`)**: Migrate `syncState(entries)` off `POST /api/v1/sync/state` onto the ratified metadata batch endpoint (`POST /api/v1/sync/metadata` or equivalent), reserving `POST /api/v1/sync/state` strictly for peer playback state with authenticated `device_id`.
5. **`CT-04` (`SyncManifestDto.kt`, catalog DTOs)**: Align field units (`duration_ms`), nullability, and `cur2_*` cursor pagination, plus adopt `/api/v1/artists` once ratified.
6. **Tests to gate adoption**: Add Kotlinx roundtrip tests against Micro Server sanitized fixtures (`docs/k22-r4/R4_CONTRACT_BUNDLE/`) and run `R1732HomeMembershipLabTest`, `R1732PinLabTest`, and `:michi-link-client:testDebugUnitTest` against the strict-HTTPS Docker candidate.

### Physical `H20` Operator Prerequisites (Not Executed Here)
1. Load and verify the exact `linux/amd64` TAR using `sha256sum -c SHA256SUMS` and `docker load -i <tar>`.
2. Export a pre-upgrade `/api/v1/backup/bundle` and snapshot `/config` (SQLite DB + `server_id` + `cursor_hmac.key` + TLS keys) before touching the ZimaOS host (schema upgrades additively `60 -> 61`; in-place downgrade to schema 60 is unsupported).
3. Start the container with `/music:ro`, explicit writable `/config` and `/cache`, and strict HTTPS certificate/SPKI pinning.
4. Confirm `/api/v1/server/info` preserves `server_id` and `michi_id`, then execute physical Android handset PIN + Home pairing, AirCat Pull/Push, and playback control, collecting sanitized logs before clearing `H20_PHYSICAL`.
